import { randomUUID } from "node:crypto";
import { and, asc, eq, sql } from "drizzle-orm";
import { beforeEach, expect, it } from "vitest";
import { db, writeTx } from "@/lib/db";
import {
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
import { changesSince } from "@/lib/sync/changes";
import { ingestEvents, StreamForkedError } from "@/lib/sync/ingest";
import type { DeviceEvent, EventPayload, EventType } from "@/lib/sync/protocol";
import { resetData } from "./harness";

const AT = 1797664443120;
const EVENT = "1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d";
const GROUP = "2b3c4d5e-6f7a-4b8c-9d0e-1f2a3b4c5d6e";

let deviceId: string;
let streamId: string;

beforeEach(async () => {
  await resetData();
  [{ id: deviceId }] = await db.insert(devices).values({ name: "Tahvel 1" }).returning();
  streamId = randomUUID();
});

function event<T extends EventType>(seq: number, type: T, payload: EventPayload<T>, atMs = AT): DeviceEvent {
  return { id: randomUUID(), seq, atMs, type, payload };
}

const saved = (seq: number, competitorId: string, overrides: Partial<EventPayload<"registration.saved">> = {}, atMs = AT) =>
  event(
    seq,
    "registration.saved",
    {
      eventId: EVENT,
      competitorId,
      courseId: null,
      competitionGroupId: GROUP,
      priceCents: 1200,
      paidCents: 1200,
      paymentMethod: "cash",
      payingGroupId: null,
      voucherId: null,
      ...overrides,
    },
    atMs,
  );

const upload = (events: DeviceEvent[], stream = streamId) => writeTx((tx) => ingestEvents(tx, deviceId, stream, events));

const stored = () => db.select().from(deviceEvents).orderBy(asc(deviceEvents.position));
const statuses = async () => (await stored()).map((row) => row.applyStatus);
const registration = (competitorId: string) =>
  db
    .select()
    .from(registrations)
    .where(and(eq(registrations.eventId, EVENT), eq(registrations.eolCode, competitorId)))
    .then((rows) => rows[0]);
const competitor = (eolCode: string) =>
  db.select().from(competitors).where(eq(competitors.eolCode, eolCode)).then((rows) => rows[0]);
const corrections = (eolCode: string) =>
  db
    .select({
      field: competitorCorrections.field,
      value: competitorCorrections.value,
      status: competitorCorrections.status,
      before: competitorCorrections.sourceValueBefore,
    })
    .from(competitorCorrections)
    .where(eq(competitorCorrections.eolCode, eolCode))
    .orderBy(asc(competitorCorrections.field));
const epoch = () => db.select().from(syncMeta).then((rows) => rows[0].epoch);

// ---- streams (protocol.md 4.3) ----

it("stores events in order and acknowledges the head", async () => {
  expect(await upload([])).toBe(0);
  expect(await upload([saved(1, "100"), saved(2, "101")])).toBe(2);
  expect(await upload([saved(3, "102")])).toBe(3);
  expect(await upload([])).toBe(3);
  expect((await stored()).map((row) => [row.seq, row.applyStatus])).toEqual([
    [1, "applied"],
    [2, "applied"],
    [3, "applied"],
  ]);
});

it("skips a batch it already has: the same rows, the same acknowledgement, nothing applied twice", async () => {
  const batch = [saved(1, "100"), saved(2, "101")];
  expect(await upload(batch)).toBe(2);
  const before = { events: await stored(), registration: await registration("100") };

  expect(await upload(batch)).toBe(2);
  // overlapping the head: 2 is skipped, 3 is new
  expect(await upload([batch[1], saved(3, "102")])).toBe(3);

  expect((await stored()).slice(0, 2)).toEqual(before.events);
  expect(await stored()).toHaveLength(3);
  expect(await registration("100")).toEqual(before.registration);
});

it("answers a different event at a known position with a fork, and stores nothing from that request", async () => {
  await upload([saved(1, "100"), saved(2, "101")]);
  // 3 would be acceptable on its own; the forked 2 after it takes the whole request down
  await expect(upload([saved(3, "102"), saved(2, "999")])).rejects.toBeInstanceOf(StreamForkedError);
  expect(await stored()).toHaveLength(2);
  expect(await registration("102")).toBeUndefined();
  expect(await upload([])).toBe(2);
});

it("stops at a gap and keeps what came before it", async () => {
  const before = await epoch();
  expect(await upload([saved(1, "100"), saved(3, "102"), saved(4, "103")])).toBe(1);
  expect(await stored()).toHaveLength(1);
  expect(await registration("102")).toBeUndefined();
  expect(await epoch()).toBe(before);
});

it("takes a gap at the first event as its own data loss: stores nothing and changes the epoch", async () => {
  await upload([saved(1, "100")]);
  const before = await epoch();
  expect(await upload([saved(5, "104"), saved(6, "105")])).toBe(1);
  expect(await stored()).toHaveLength(1);
  expect(await epoch()).not.toBe(before);

  // the same for a stream it has never heard of
  const again = await epoch();
  expect(await upload([saved(42, "106")], randomUUID())).toBe(0);
  expect(await epoch()).not.toBe(again);
});

it("stores an event it already holds from another stream, without applying it again", async () => {
  const first = saved(1, "100");
  const cancel = event(2, "registration.cancelled", { eventId: EVENT, competitorId: "100" });
  await upload([first, cancel]);

  // after a fork the tablet uploads its whole log under a new stream, then carries on
  const newStream = randomUUID();
  expect(await upload([first, cancel, saved(3, "101")], newStream)).toBe(3);
  expect(await statuses()).toEqual(["applied", "applied", "duplicate", "duplicate", "applied"]);
  expect((await registration("100")).cancelledAt).not.toBeNull();
  expect(await registration("101")).toBeDefined();
});

it("applies events in the order they arrive, whatever the tablet clocks say", async () => {
  await upload([saved(1, "100", { paidCents: 500 }, AT)]);
  await upload([saved(1, "100", { paidCents: 700 }, AT - 3_600_000)], randomUUID());
  expect(await registration("100")).toMatchObject({ paidCents: 700, changedAt: new Date(AT - 3_600_000) });
});

// ---- applying (protocol.md 4.4) ----

it("flags an event it cannot apply and carries on with the ones after it", async () => {
  const batch = [
    saved(1, "100"),
    { ...saved(2, "101"), payload: { eventId: EVENT, competitorId: "101", priceCents: "free" } },
    { id: randomUUID(), seq: 3, atMs: AT, type: "registration.teleported", payload: {} },
    // fails inside the database, not in validation: the clock value is outside any calendar
    saved(4, "103", {}, 9e15),
    saved(5, "104"),
  ];
  expect(await upload(batch)).toBe(5);

  const rows = await stored();
  expect(rows.map((row) => row.applyStatus)).toEqual(["applied", "failed", "failed", "failed", "applied"]);
  expect(rows[1].applyNote).toContain("priceCents");
  expect(rows[1].payload).toEqual(batch[1].payload);
  expect(rows[2].applyNote).toContain("registration.teleported");
  expect(rows[3].applyNote).toBeTruthy();
  expect(await registration("100")).toBeDefined();
  expect(await registration("101")).toBeUndefined();
  // nothing of the failed event is left behind, not even the bare competitor it inserted first
  expect(await competitor("103")).toBeUndefined();
  expect(await registration("104")).toBeDefined();
});

it("registration.saved creates, changes and brings back a registration", async () => {
  await upload([saved(1, "100")]);
  const created = await registration("100");
  expect(created).toMatchObject({
    courseId: null,
    competitionGroupId: GROUP,
    priceCents: 1200,
    paidCents: 1200,
    paymentMethod: "cash",
    paymentGroupId: null,
    voucherId: null,
    deviceId,
    registeredAt: new Date(AT),
    changedAt: new Date(AT),
    cancelledAt: null,
  });
  // nobody the directory knows: a bare, provisional row
  expect(await competitor("100")).toMatchObject({ firstName: "", lastName: "", gender: null, sourceFirstSeenAt: null });

  const course = randomUUID();
  await upload([saved(2, "100", { courseId: course, paidCents: 0, paymentMethod: "stebby" }, AT + 1000)]);
  const changed = await registration("100");
  expect(changed).toMatchObject({
    courseId: course,
    paidCents: 0,
    paymentMethod: "stebby",
    registeredAt: new Date(AT),
    changedAt: new Date(AT + 1000),
  });
  expect(changed.rev).toBeGreaterThan(created.rev);

  await upload([event(3, "registration.cancelled", { eventId: EVENT, competitorId: "100" }, AT + 2000)]);
  const cancelled = await registration("100");
  expect(cancelled).toMatchObject({ cancelledAt: new Date(AT + 2000), changedAt: new Date(AT + 2000), paymentMethod: "stebby" });
  expect(cancelled.rev).toBeGreaterThan(changed.rev);

  await upload([saved(4, "100", {}, AT + 3000)]);
  expect(await registration("100")).toMatchObject({ cancelledAt: null, paymentMethod: "cash", registeredAt: new Date(AT) });
});

it("registration.saved keeps a known competitor as the register has them", async () => {
  await writeTx((tx) =>
    tx.insert(competitors).values({ eolCode: "100", firstName: "Mari", lastName: "Tamm", sourceFirstSeenAt: new Date() }),
  );
  const before = await competitor("100");
  await upload([saved(1, "100")]);
  expect(await competitor("100")).toEqual(before);
});

it("registration.saved stores a paying group and voucher exactly as sent", async () => {
  // none of these exist in the portal, and two registrations name the same voucher
  const payingGroupId = randomUUID();
  const voucherId = randomUUID();
  await upload([
    saved(1, "100", { paymentMethod: "other", paidCents: 0, payingGroupId, voucherId }),
    saved(2, "101", { paymentMethod: "other", paidCents: 0, payingGroupId, voucherId }),
    // a voucher group taken on the competitor's word
    saved(3, "102", { paymentMethod: "other", paidCents: 0, payingGroupId, voucherId: null }),
  ]);
  expect(await statuses()).toEqual(["applied", "applied", "applied"]);
  expect(await registration("100")).toMatchObject({ paymentGroupId: payingGroupId, voucherId });
  expect(await registration("101")).toMatchObject({ paymentGroupId: payingGroupId, voucherId });
  expect(await registration("102")).toMatchObject({ paymentGroupId: payingGroupId, voucherId: null });
});

it("registration.cancelled without a registration is skipped", async () => {
  await upload([event(1, "registration.cancelled", { eventId: EVENT, competitorId: "100" })]);
  expect(await stored()).toMatchObject([{ applyStatus: "skipped", applyNote: "No such registration" }]);
  expect(await registration("100")).toBeUndefined();
});

it("competitor.added for a new code creates a bare row and keeps the desk's values as corrections", async () => {
  await writeTx((tx) => tx.insert(reservedCodes).values({ code: "99001" }));
  await upload([event(1, "competitor.added", { competitorId: "99001", birthYear: 2012, gender: "female", reserved: true })]);

  expect(await competitor("99001")).toMatchObject({
    firstName: "",
    lastName: "",
    gender: null,
    birthDate: null,
    sourceFirstSeenAt: null,
    deletedAt: null,
  });
  expect(await corrections("99001")).toEqual([
    { field: "birth", value: "2012", status: "open", before: null },
    { field: "gender", value: "female", status: "open", before: null },
  ]);
  expect(await db.select().from(reservedCodes)).toMatchObject([{ code: "99001", claimedAt: new Date(AT), claimedByDevice: deviceId }]);
  expect(await stored()).toMatchObject([{ applyStatus: "applied", applyNote: null }]);

  // nothing known about the person: no corrections at all
  await upload([event(2, "competitor.added", { competitorId: "99002", birthYear: null, gender: null, reserved: false })]);
  expect(await competitor("99002")).toBeDefined();
  expect(await corrections("99002")).toEqual([]);
});

it("competitor.added for a code the register has leaves the register's data alone", async () => {
  await writeTx(async (tx) => {
    await tx.insert(competitors).values([
      { eolCode: "100", firstName: "Mari", lastName: "Tamm", gender: "female", birthDate: "1987-04-12", sourceFirstSeenAt: new Date() },
      { eolCode: "101", firstName: "Jüri", lastName: "Õunapuu", gender: "male", birthDate: "1970-01-31", sourceFirstSeenAt: new Date() },
    ]);
    // a typed code that happens to be on the reserved list is claimed too
    await tx.insert(reservedCodes).values({ code: "101" });
  });
  const before = [await competitor("100"), await competitor("101")];

  await upload([
    event(1, "competitor.added", { competitorId: "100", birthYear: 1987, gender: "female", reserved: false }),
    event(2, "competitor.added", { competitorId: "101", birthYear: 1971, gender: "female", reserved: false }),
  ]);

  expect([await competitor("100"), await competitor("101")]).toEqual(before);
  // the desk agrees with the register: the rows are there, already resolved
  expect(await corrections("100")).toEqual([
    { field: "birth", value: "1987", status: "resolved", before: "1987-04-12" },
    { field: "gender", value: "female", status: "resolved", before: "female" },
  ]);
  // the collision is in front of an admin
  expect(await corrections("101")).toEqual([
    { field: "birth", value: "1971", status: "open", before: "1970-01-31" },
    { field: "gender", value: "female", status: "open", before: "male" },
  ]);
  expect((await db.select().from(reservedCodes))[0].claimedAt).toEqual(new Date(AT));
});

it("competitor.added notes a reserved code that was already claimed or is unknown", async () => {
  await writeTx((tx) => tx.insert(reservedCodes).values({ code: "99001", claimedAt: new Date(0) }));
  await upload([
    event(1, "competitor.added", { competitorId: "99001", birthYear: null, gender: null, reserved: true }),
    event(2, "competitor.added", { competitorId: "99002", birthYear: null, gender: null, reserved: true }),
  ]);
  const rows = await stored();
  expect(rows.map((row) => row.applyStatus)).toEqual(["applied", "applied"]);
  expect(rows[0].applyNote).toContain("already claimed");
  expect(rows[1].applyNote).toContain("already claimed");
  expect((await db.select().from(reservedCodes))[0].claimedAt).toEqual(new Date(0));
  expect(await competitor("99002")).toBeDefined();
});

it("competitor.added brings back a competitor the register had dropped", async () => {
  await writeTx((tx) =>
    tx.insert(competitors).values({ eolCode: "100", lastName: "Tamm", sourceFirstSeenAt: new Date(), deletedAt: new Date() }),
  );
  await upload([event(1, "competitor.added", { competitorId: "100", birthYear: null, gender: null, reserved: false })]);
  expect(await competitor("100")).toMatchObject({ lastName: "Tamm", deletedAt: null, sourceFirstSeenAt: null });
});

it("competitor.corrected keeps one open correction per field, and resolves one the register agrees with", async () => {
  await writeTx((tx) =>
    tx.insert(competitors).values({ eolCode: "100", gender: "female", birthDate: "1987-04-12", sourceFirstSeenAt: new Date() }),
  );
  const before = await competitor("100");

  await upload([event(1, "competitor.corrected", { competitorId: "100", gender: "male", birth: null })]);
  expect(await corrections("100")).toEqual([{ field: "gender", value: "male", status: "open", before: "female" }]);

  // a newer correction replaces the value; a field left null is not touched
  await upload([event(2, "competitor.corrected", { competitorId: "100", gender: null, birth: "1988-01-01" })]);
  expect(await corrections("100")).toEqual([
    { field: "birth", value: "1988-01-01", status: "open", before: "1987-04-12" },
    { field: "gender", value: "male", status: "open", before: "female" },
  ]);

  // back to what the register says: resolved. A year alone agrees with any date in that year.
  await upload([event(3, "competitor.corrected", { competitorId: "100", gender: "female", birth: "1987" })]);
  expect(await corrections("100")).toEqual([
    { field: "birth", value: "1987", status: "resolved", before: "1987-04-12" },
    { field: "gender", value: "female", status: "resolved", before: "female" },
  ]);
  const [resolved] = await db.select().from(competitorCorrections).where(eq(competitorCorrections.field, "birth"));
  expect(resolved).toMatchObject({ resolvedBy: "register", deviceId, correctedAt: new Date(AT) });
  expect(resolved.resolvedAt).not.toBeNull();

  // and a correction after that reopens it
  await upload([event(4, "competitor.corrected", { competitorId: "100", gender: null, birth: "1987-04-13" })]);
  expect((await corrections("100"))[0]).toEqual({ field: "birth", value: "1987-04-13", status: "open", before: "1987-04-12" });
  const [reopened] = await db.select().from(competitorCorrections).where(eq(competitorCorrections.field, "birth"));
  expect(reopened).toMatchObject({ resolvedAt: null, resolvedBy: null });
  expect(reopened.rev).toBeGreaterThan(resolved.rev);

  expect(await competitor("100")).toEqual(before);
});

it("competitor.corrected for an unknown competitor creates a bare row first", async () => {
  await upload([event(1, "competitor.corrected", { competitorId: "555", gender: "male", birth: "2001" })]);
  expect(await competitor("555")).toMatchObject({ gender: null, birthDate: null, sourceFirstSeenAt: null });
  expect(await corrections("555")).toEqual([
    { field: "birth", value: "2001", status: "open", before: null },
    { field: "gender", value: "male", status: "open", before: null },
  ]);
});

it("group.memberAdded adds a member, brings back a removed one and keeps a current one's price", async () => {
  const [group] = await writeTx(async (tx) => {
    const created = await tx.insert(paymentGroups).values({ name: "Kool nr 7" }).returning();
    await tx.insert(paymentGroupMembers).values([
      { paymentGroupId: created[0].id, eolCode: "removed", priceOverrideCents: 300, deletedAt: new Date() },
      { paymentGroupId: created[0].id, eolCode: "current", priceOverrideCents: 650 },
    ]);
    return created;
  });
  const before = await db.select().from(paymentGroupMembers).where(eq(paymentGroupMembers.eolCode, "current"));

  await upload(
    ["new", "removed", "current"].map((competitorId, index) =>
      event(index + 1, "group.memberAdded", { paymentGroupId: group.id, competitorId }),
    ),
  );

  expect(await statuses()).toEqual(["applied", "applied", "applied"]);
  const members = await db.select().from(paymentGroupMembers).orderBy(asc(paymentGroupMembers.eolCode));
  expect(members.map((member) => [member.eolCode, member.priceOverrideCents, member.deletedAt])).toEqual([
    ["current", 650, null],
    ["new", null, null],
    ["removed", null, null],
  ]);
  // unchanged, but sent to tablets again
  expect(members[0].rev).toBeGreaterThan(before[0].rev);
});

it("group.memberAdded is skipped for a group that is deleted, unknown, automatic or works with vouchers", async () => {
  const groups = await writeTx((tx) =>
    tx
      .insert(paymentGroups)
      .values([
        { name: "deleted", deletedAt: new Date() },
        { name: "auto", autoFromRegistrations: true },
        { name: "vouchers", usesVouchers: true },
      ])
      .returning(),
  );
  await upload(
    [...groups.map((group) => group.id), randomUUID()].map((paymentGroupId, index) =>
      event(index + 1, "group.memberAdded", { paymentGroupId, competitorId: "100" }),
    ),
  );
  const rows = await stored();
  expect(rows.map((row) => row.applyStatus)).toEqual(["skipped", "skipped", "skipped", "skipped"]);
  expect(rows.every((row) => row.applyNote)).toBe(true);
  expect(await db.select().from(paymentGroupMembers)).toEqual([]);
});

// ---- what tablets get back (protocol.md 4.4) ----

it("gives every row an event addresses a new rev, even when the event changes nothing", async () => {
  const [group] = await writeTx(async (tx) => {
    await tx.insert(reservedCodes).values({ code: "100" });
    return tx.insert(paymentGroups).values({ name: "Kool nr 7" }).returning();
  });
  const batch = (seq: number) => [
    event(seq, "competitor.added", { competitorId: "100", birthYear: 2012, gender: null, reserved: true }),
    event(seq + 1, "competitor.corrected", { competitorId: "100", gender: "female", birth: null }),
    event(seq + 2, "group.memberAdded", { paymentGroupId: group.id, competitorId: "100" }),
    saved(seq + 3, "100"),
  ];
  // everything but the revision and what records the event itself
  const rows = async () => {
    const found = {
      registration: await registration("100"),
      corrections: await db.select().from(competitorCorrections).orderBy(asc(competitorCorrections.field)),
      member: (await db.select().from(paymentGroupMembers))[0],
      reservedCode: (await db.select().from(reservedCodes))[0],
    };
    const all = [found.registration, ...found.corrections, found.member, found.reservedCode];
    return {
      revs: all.map((row) => row.rev),
      data: all.map(({ rev: _rev, updatedAt: _updatedAt, ...row }) => ({ ...row, lastDeviceEventPosition: 0, deviceEventPosition: 0 })),
    };
  };

  await upload(batch(1));
  const before = await rows();
  await upload(batch(5));
  const again = await rows();
  expect(again.data).toEqual(before.data);
  expect(again.revs).toHaveLength(5);
  again.revs.forEach((rev, index) => expect(rev, `row ${index}`).toBeGreaterThan(before.revs[index]));

  // cancelling twice, and a member of a group that no longer takes members
  await writeTx((tx) => tx.update(paymentGroups).set({ deletedAt: new Date() }));
  const cancel = (seq: number) => event(seq, "registration.cancelled", { eventId: EVENT, competitorId: "100" });
  await upload([cancel(9)]);
  const cancelled = await rows();
  await upload([cancel(10), event(11, "group.memberAdded", { paymentGroupId: group.id, competitorId: "100" })]);
  const last = await rows();
  expect((await statuses()).slice(-2)).toEqual(["applied", "skipped"]);
  expect(last.revs[0]).toBeGreaterThan(cancelled.revs[0]);
  expect(last.revs[3]).toBeGreaterThan(cancelled.revs[3]);
});

it("sends a deleted correction row when the desk's value equals the register's", async () => {
  await writeTx((tx) =>
    tx.insert(competitors).values({ eolCode: "100", gender: "female", birthDate: "1987-04-12", sourceFirstSeenAt: new Date() }),
  );
  const since = (await competitor("100")).rev;
  await upload([
    event(1, "competitor.added", { competitorId: "100", birthYear: 1987, gender: null, reserved: false }),
    event(2, "competitor.corrected", { competitorId: "100", gender: "female", birth: null }),
  ]);
  const { rows } = await changesSince(db, "core", since, 1000);
  expect(rows.map((row) => [row.c, row.del, row.body])).toEqual([
    ["correction", true, { competitorId: "100", field: "birth", value: "1987" }],
    ["correction", true, { competitorId: "100", field: "gender", value: "female" }],
  ]);
});

// ---- what cannot be stored ----

it("stores an event without its NUL characters instead of failing the upload for good", async () => {
  await expect(db.execute(sql`select ${'{"a":"\\u0000"}'}::jsonb`)).rejects.toThrow();

  const first = saved(1, "1\u000000");
  Object.assign(first.payload, { "no\u0000te": ["x\u0000y", { deep: "\u0000" }] });
  const batch = [first, { id: randomUUID(), seq: 2, atMs: AT, type: "registration.\u0000saved", payload: {} }, saved(3, "101")];
  expect(await upload(batch)).toBe(3);

  const rows = await stored();
  expect(rows.map((row) => [row.type, row.applyStatus])).toEqual([
    ["registration.saved", "applied"],
    ["registration.saved", "failed"],
    ["registration.saved", "applied"],
  ]);
  expect(rows[0].payload).toMatchObject({ competitorId: "100", note: ["xy", { deep: "" }] });
  expect(await registration("100")).toBeDefined();
  // sent again, it is the event already stored
  expect(await upload(batch)).toBe(3);
  expect(await stored()).toHaveLength(3);
});
