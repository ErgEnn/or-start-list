import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { gunzipSync } from "node:zlib";
import { eq } from "drizzle-orm";
import { NextRequest } from "next/server";
import { beforeEach, expect, it, vi } from "vitest";
import { POST as issueCode } from "@/app/api/admin/devices/[id]/pairing-code/route";
import { POST as revoke } from "@/app/api/admin/devices/[id]/revoke/route";
import { GET as listDevices, POST as createDevice } from "@/app/api/admin/devices/route";
import { GET as getChanges } from "@/app/api/sync/v1/changes/route";
import { POST as postEvents } from "@/app/api/sync/v1/events/route";
import { POST as pair } from "@/app/api/sync/v1/pair/route";
import { auth } from "@/auth";
import { db, writeTx } from "@/lib/db";
import {
  adminUsers,
  competitorCorrections,
  competitors,
  deviceEvents,
  devices,
  paymentGroupMembers,
  paymentGroups,
  registrations,
  reservedCodes,
  syncMeta,
} from "@/lib/db/schema";
import {
  changesResponseSchema,
  errorSchema,
  pairResponseSchema,
  pushResponseSchema,
  type ChangesResponse,
  type Lane,
  type PushResponse,
} from "@/lib/sync/protocol";
import { resetData } from "./harness";

const fixture = (name: string) =>
  JSON.parse(readFileSync(new URL(`../../../protocol/fixtures/${name}`, import.meta.url), "utf8"));
const pushFixture = fixture("push.request.json");

let adminId: string;
let token: string;
let deviceId: string;

const asAdmin = () => vi.mocked(auth).mockResolvedValue({ user: { id: adminId }, expires: "" } as never);
const signedOut = () => vi.mocked(auth).mockResolvedValue(null as never);
const adminRequest = (body?: unknown) =>
  new NextRequest("http://portal/api/admin/devices", { method: "POST", body: body === undefined ? undefined : JSON.stringify(body) });
const withId = (id: string) => ({ params: Promise.resolve({ id }) });
const noParams = { params: Promise.resolve({}) };

let address = 0;
function pairRequest(body: unknown, from = `10.0.0.${++address}`) {
  return pair(
    new Request("http://portal/api/sync/v1/pair", {
      method: "POST",
      headers: { "x-forwarded-for": `1.2.3.4, ${from}` },
      body: typeof body === "string" ? body : JSON.stringify(body),
    }),
  );
}

async function newDevice(name: string) {
  asAdmin();
  const created = await (await createDevice(adminRequest({ name }), noParams)).json();
  signedOut();
  return created as { device: { id: string; name: string }; pairingCode: string };
}

const push = (body: unknown, bearer = token) =>
  postEvents(
    new Request("http://portal/api/sync/v1/events", {
      method: "POST",
      headers: { authorization: `Bearer ${bearer}` },
      body: typeof body === "string" ? body : JSON.stringify(body),
    }),
  );

const changes = (query: string, bearer = token) =>
  getChanges(new Request(`http://portal/api/sync/v1/changes?${query}`, { headers: { authorization: `Bearer ${bearer}` } }));

async function download(lane: Lane, since = 0): Promise<ChangesResponse> {
  const response = await changes(`lane=${lane}&since=${since}`);
  expect(response.status).toBe(200);
  const body = await response.json();
  expect(changesResponseSchema.parse(body)).toEqual(body);
  return body;
}

async function expectError(response: Response, status: number, code: string) {
  expect(response.status).toBe(status);
  const body = await response.json();
  expect(errorSchema.parse(body)).toEqual(body);
  expect(body.error.code).toBe(code);
  return body;
}

const epoch = () => db.select().from(syncMeta).then((rows) => rows[0].epoch);

beforeEach(async () => {
  await resetData();
  [{ id: adminId }] = await db
    .insert(adminUsers)
    .values({ username: "admin", passwordHash: "x", passwordSalt: "x", displayName: "Admin" })
    .returning();
  const created = await newDevice("Tahvel 1");
  deviceId = created.device.id;
  ({ token } = await (await pairRequest({ ...fixture("pair.request.json"), code: created.pairingCode })).json());
});

// ---- pairing ----

it("pair: exchanges the code for a token, once", async () => {
  const { pairingCode, device } = await newDevice("Tahvel 2");
  const request = { ...fixture("pair.request.json"), code: pairingCode };

  const response = await pairRequest(request);
  expect(response.status).toBe(200);
  expect(response.headers.get("access-control-allow-origin")).toBeNull();
  const body = await response.json();
  expect(pairResponseSchema.parse(body)).toEqual(body);
  expect(body).toMatchObject({ deviceId: device.id, deviceName: "Tahvel 2" });
  expect(body.token).toMatch(/^ord_[A-Za-z0-9_-]{43}$/);

  // used, wrong and malformed
  const used = await expectError(await pairRequest(request), 400, "pairing_invalid");
  const wrong = await expectError(await pairRequest({ ...request, code: "00000000" }), 400, "pairing_invalid");
  expect(used).toEqual(wrong);
  await expectError(await pairRequest({ code: pairingCode }), 400, "bad_request");
  await expectError(await pairRequest("not json"), 400, "bad_request");
});

it("pair: limits failed attempts per address", async () => {
  const request = { ...fixture("pair.request.json"), code: "00000000" };
  for (let attempt = 0; attempt < 10; attempt++) {
    await expectError(await pairRequest(request, "10.9.9.9"), 400, "pairing_invalid");
  }
  const limited = await pairRequest(request, "10.9.9.9");
  await expectError(limited, 429, "rate_limited");
  expect(Number(limited.headers.get("retry-after"))).toBeGreaterThan(0);
  expect(Number(limited.headers.get("retry-after"))).toBeLessThanOrEqual(300);

  // a right code does not get through either, and other addresses are not affected
  const { pairingCode } = await newDevice("Tahvel 2");
  await expectError(await pairRequest({ ...request, code: pairingCode }, "10.9.9.9"), 429, "rate_limited");
  expect((await pairRequest({ ...request, code: pairingCode }, "10.9.9.8")).status).toBe(200);
});

// ---- authentication ----

it("sync routes answer 401 without a valid token, in the fixture's words", async () => {
  for (const response of [
    await push(pushFixture, "ord_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
    await changes("lane=core", "nonsense"),
    await postEvents(new Request("http://portal/api/sync/v1/events", { method: "POST", body: "{}" })),
    await getChanges(new Request("http://portal/api/sync/v1/changes?lane=core")),
  ]) {
    expect(response.status).toBe(401);
    expect(await response.json()).toEqual(fixture("error.json"));
  }
  expect(await db.select().from(deviceEvents)).toEqual([]);
});

it("a revoked device is locked out of both sync routes", async () => {
  expect((await changes("lane=core")).status).toBe(200);
  asAdmin();
  expect((await revoke(adminRequest(), withId(deviceId))).status).toBe(200);
  await expectError(await push({ ...pushFixture, events: [] }), 401, "unauthorized");
  await expectError(await changes("lane=core"), 401, "unauthorized");
});

// ---- upload ----

it("events: the fixture's upload ends up in the tables and comes back through the download", async () => {
  const groupId = pushFixture.events[2].payload.paymentGroupId;
  await writeTx(async (tx) => {
    await tx.insert(paymentGroups).values({ id: groupId, name: "Kool nr 7" });
    await tx.insert(reservedCodes).values({ code: "99001" });
    await tx.insert(competitors).values({ eolCode: "10452", lastName: "Tamm", gender: "female", birthDate: "1986-04-12", sourceFirstSeenAt: new Date() });
  });
  const before = await epoch();

  // the fixture is the tail of a log; here the same five events start one
  const request = {
    ...pushFixture,
    headSeq: 5,
    events: pushFixture.events.map((event: object, index: number) => ({ ...event, seq: index + 1 })),
  };
  const response = await push(request);
  expect(response.status).toBe(200);
  const body: PushResponse = await response.json();
  expect(pushResponseSchema.parse(body)).toEqual(body);
  expect(body.ackedSeq).toBe(5);
  expect(body.epoch).toBe(before);
  expect(Math.abs(body.serverTimeMs - Date.now())).toBeLessThan(60_000);

  // the heartbeat
  const [device] = await db.select().from(devices).where(eq(devices.id, deviceId));
  expect(device).toMatchObject({ appVersion: "2.0.0", platform: "windows", pendingCount: 5, lastError: null });
  expect(device.lastSeenAt).not.toBeNull();

  expect((await db.select().from(deviceEvents).orderBy(deviceEvents.seq)).map((event) => [event.type, event.applyStatus])).toEqual([
    ["competitor.added", "applied"],
    ["competitor.corrected", "applied"],
    ["group.memberAdded", "applied"],
    ["registration.saved", "applied"],
    // the fixture cancels a registration this portal never had
    ["registration.cancelled", "skipped"],
  ]);

  // every lane's head is what a download from nothing ends on
  const core = await download("core");
  const registrationLane = await download("registrations");
  const directory = await download("directory");
  expect(body.heads).toEqual({ core: core.next, registrations: registrationLane.next, directory: directory.next });

  const saved = pushFixture.events[3].payload;
  expect(registrationLane.rows.map((row) => row.body)).toEqual([{ ...saved, cancelled: false, changedAtMs: pushFixture.events[3].atMs }]);
  expect(core.rows.filter((row) => row.c !== "paymentGroup").map((row) => [row.c, row.del, row.body])).toEqual(
    expect.arrayContaining([
      ["reservedCode", false, { code: "99001", claimed: true }],
      ["groupMember", false, { paymentGroupId: groupId, competitorId: "10452", priceOverrideCents: null }],
      ["correction", false, { competitorId: "10452", field: "birth", value: "1987" }],
      ["correction", false, { competitorId: "99001", field: "birth", value: "2012" }],
      ["correction", false, { competitorId: "99001", field: "gender", value: "female" }],
    ]),
  );
  expect(directory.rows.map((row) => row.body)).toEqual(
    expect.arrayContaining([expect.objectContaining({ id: "99001", provisional: true }), expect.objectContaining({ id: "10452", lastName: "Tamm" })]),
  );

  // the response was lost and the tablet sends it all again: same answer, nothing changes
  const again: PushResponse = await (await push(request)).json();
  expect(again).toEqual({ ...body, serverTimeMs: again.serverTimeMs });
  expect(await db.select().from(deviceEvents)).toHaveLength(5);
});

it("events: a log that starts beyond what the portal holds is not stored, and the epoch changes", async () => {
  const before = await epoch();
  const response = await push(pushFixture); // seq 42..46 on a stream the portal has never seen
  expect(response.status).toBe(200);
  const body: PushResponse = await response.json();
  expect(body.ackedSeq).toBe(0);
  expect(body.epoch).not.toBe(before);
  expect(body.epoch).toBe(await epoch());
  expect(await db.select().from(deviceEvents)).toEqual([]);
});

it("events: an idle heartbeat is valid and repeats the acknowledgement", async () => {
  const idle = { ...pushFixture, pending: 0, lastError: "DNS lookup failed", events: [] };
  expect(await (await push(idle)).json()).toMatchObject({ ackedSeq: 0, heads: { core: 0, registrations: 0, directory: 0 } });

  await push({ ...pushFixture, events: [{ ...pushFixture.events[3], seq: 1 }] });
  const body: PushResponse = await (await push(idle)).json();
  expect(body.ackedSeq).toBe(1);
  expect(body.heads.registrations).toBeGreaterThan(0);
  expect((await db.select().from(devices).where(eq(devices.id, deviceId)))[0]).toMatchObject({
    pendingCount: 0,
    lastError: "DNS lookup failed",
  });
});

it("events: a fork is 409 and stores nothing", async () => {
  const first = { ...pushFixture.events[3], seq: 1 };
  await push({ ...pushFixture, events: [first] });
  const second = { ...first, id: randomUUID(), seq: 2, payload: { ...first.payload, competitorId: "777" } };
  const forked = { ...pushFixture, events: [{ ...first, id: randomUUID() }, second] };
  await expectError(await push(forked), 409, "stream_forked");
  expect(await db.select().from(deviceEvents)).toHaveLength(1);
  expect(await db.select().from(registrations)).toHaveLength(1);

  // the tablet's reaction: everything again under a new stream; the portal knows the first event
  const response = await push({ ...forked, streamId: randomUUID(), events: [first, forked.events[1]] });
  expect((await response.json()).ackedSeq).toBe(2);
  expect((await db.select().from(deviceEvents).orderBy(deviceEvents.position)).map((event) => event.applyStatus)).toEqual([
    "applied",
    "duplicate",
    "applied",
  ]);
  expect(await db.select().from(registrations)).toHaveLength(2);
});

it("events: an event that cannot be applied is still acknowledged", async () => {
  const response = await push({
    ...pushFixture,
    events: [
      { ...pushFixture.events[3], seq: 1, payload: { nonsense: true } },
      { ...pushFixture.events[3], id: randomUUID(), seq: 2 },
    ],
  });
  expect((await response.json()).ackedSeq).toBe(2);
  expect((await db.select().from(deviceEvents).orderBy(deviceEvents.seq)).map((event) => event.applyStatus)).toEqual(["failed", "applied"]);
});

it("events: enforces the limits and refuses a malformed envelope", async () => {
  const many = (count: number) =>
    Array.from({ length: count }, (_, index) => ({ ...pushFixture.events[3], id: randomUUID(), seq: index + 1 }));
  await expectError(await push({ ...pushFixture, events: many(201) }), 413, "batch_too_large");
  await expectError(await push({ ...pushFixture, lastError: "x".repeat(256 * 1024), events: [] }), 413, "batch_too_large");
  expect(await db.select().from(deviceEvents)).toEqual([]);
  expect((await (await push({ ...pushFixture, events: many(200) })).json()).ackedSeq).toBe(200);

  for (const broken of [
    "not json",
    { ...pushFixture, streamId: "not-a-uuid" },
    { ...pushFixture, events: [{ ...pushFixture.events[0], seq: 0 }] },
    { ...pushFixture, events: [{ ...pushFixture.events[0], id: "42" }] },
    { ...pushFixture, events: [{ ...pushFixture.events[0], payload: null }] },
    { ...pushFixture, pending: 1.5 },
    { streamId: pushFixture.streamId, events: [] },
  ]) {
    await expectError(await push(broken), 400, "bad_request");
  }
});

// ---- download ----

it("changes: pages by revision and checks its parameters", async () => {
  await writeTx((tx) => tx.insert(reservedCodes).values([{ code: "99001" }, { code: "99002" }, { code: "99003" }]));

  const all = await download("core");
  expect(all.rows.map((row) => (row.body as { code: string }).code)).toEqual(["99001", "99002", "99003"]);
  expect(all.epoch).toBe(await epoch());

  const first = await (await changes("lane=core&since=0&limit=2")).json();
  expect(first).toMatchObject({ more: true, remaining: 1, next: all.rows[1].rev });
  const second = await (await changes(`lane=core&since=${first.next}&limit=2`)).json();
  expect(second).toMatchObject({ more: false, remaining: 0, next: all.next, rows: [all.rows[2]] });
  // a lane parameter alone is enough
  expect((await (await changes("lane=registrations")).json()).rows).toEqual([]);

  for (const query of ["", "lane=everything", "lane=core&limit=0", "lane=core&limit=5001", "lane=core&since=-1", "lane=core&since=abc"]) {
    await expectError(await changes(query), 400, "bad_request");
  }
});

it("changes: compresses a large page for a client that accepts gzip", async () => {
  await writeTx((tx) =>
    tx.insert(reservedCodes).values(Array.from({ length: 100 }, (_, index) => ({ code: String(99000 + index) }))),
  );
  const plain = await download("core");

  const response = await getChanges(
    new Request("http://portal/api/sync/v1/changes?lane=core", {
      headers: { authorization: `Bearer ${token}`, "accept-encoding": "gzip, deflate" },
    }),
  );
  expect(response.headers.get("content-encoding")).toBe("gzip");
  const compressed = Buffer.from(await response.arrayBuffer());
  expect(compressed.length).toBeLessThan(JSON.stringify(plain).length / 2);
  expect(JSON.parse(gunzipSync(compressed).toString())).toEqual(plain);

  // a small answer is not worth it
  const small = await getChanges(
    new Request("http://portal/api/sync/v1/changes?lane=directory", {
      headers: { authorization: `Bearer ${token}`, "accept-encoding": "gzip" },
    }),
  );
  expect(small.headers.get("content-encoding")).toBeNull();
  expect((await small.json()).rows).toEqual([]);
});

it("changes: a cursor from a future the portal never had changes the epoch", async () => {
  const before = await epoch();
  const body = await download("directory", 1_000_000_000);
  expect(body).toMatchObject({ rows: [], next: 1_000_000_000, more: false });
  expect(body.epoch).not.toBe(before);
});

// ---- admin ----

it("admin device routes answer 401 without a session", async () => {
  signedOut();
  for (const response of [
    await listDevices(adminRequest(), noParams),
    await createDevice(adminRequest({ name: "Tahvel 9" }), noParams),
    await issueCode(adminRequest(), withId(deviceId)),
    await revoke(adminRequest(), withId(deviceId)),
  ]) {
    expect(response.status).toBe(401);
  }
  expect(await db.select().from(devices)).toHaveLength(1);
  expect((await changes("lane=core")).status).toBe(200);
});

it("admin device routes create, list, issue a new code and revoke, and never show a secret", async () => {
  asAdmin();
  const created = await createDevice(adminRequest({ name: " Tahvel 2 " }), noParams);
  expect(created.status).toBe(201);
  const { device, pairingCode } = await created.json();
  expect(device.name).toBe("Tahvel 2");
  expect(pairingCode).toMatch(/^[0-9ABCDEFGHJKMNPQRSTVWXYZ]{8}$/);

  expect((await createDevice(adminRequest({ name: "Tahvel 2" }), noParams)).status).toBe(409);
  expect((await createDevice(adminRequest({ name: "  " }), noParams)).status).toBe(400);
  expect((await createDevice(adminRequest(), noParams)).status).toBe(400);

  const listed = await (await listDevices(adminRequest(), noParams)).json();
  expect(listed.devices.map((row: { name: string; status: string }) => [row.name, row.status])).toEqual([
    ["Tahvel 1", "active"],
    ["Tahvel 2", "pending"],
  ]);
  expect(JSON.stringify(listed)).not.toMatch(/hash|ord_/i);
  expect(JSON.stringify(listed)).not.toContain(pairingCode);

  const reissued = await issueCode(adminRequest(), withId(device.id));
  expect(reissued.status).toBe(200);
  const fresh = await reissued.json();
  expect(fresh.pairingCode).not.toBe(pairingCode);
  // the first code is dead, the new one pairs
  await expectError(await pairRequest({ ...fixture("pair.request.json"), code: pairingCode }), 400, "pairing_invalid");
  expect((await pairRequest({ ...fixture("pair.request.json"), code: fresh.pairingCode })).status).toBe(200);

  for (const id of [randomUUID(), "not-a-uuid"]) {
    expect((await issueCode(adminRequest(), withId(id))).status).toBe(404);
    expect((await revoke(adminRequest(), withId(id))).status).toBe(404);
  }
  expect((await db.select().from(paymentGroupMembers)).length + (await db.select().from(competitorCorrections)).length).toBe(0);
});

it("a NUL character in the heartbeat or pairing fields does not fail the request", async () => {
  const response = await push({
    ...pushFixture,
    events: [],
    headSeq: 0,
    lastError: "timed\u0000out",
    app: { version: "2.0\u0000.0", os: "windows" },
  });
  expect(response.status).toBe(200);
  const [device] = await db.select().from(devices).where(eq(devices.id, deviceId));
  expect(device.lastError).toBe("timedout");
  expect(device.appVersion).toBe("2.0.0");

  const created = await newDevice("Tahvel 2");
  const paired = await pairRequest({ code: created.pairingCode, app: { version: "2.0.0", os: "win\u0000dows" } });
  expect(paired.status).toBe(200);
});
