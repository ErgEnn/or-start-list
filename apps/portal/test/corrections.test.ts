import { randomUUID } from "node:crypto";
import { eq } from "drizzle-orm";
import { NextRequest } from "next/server";
import { beforeEach, expect, it, vi } from "vitest";
import { GET as searchRoute } from "@/app/api/admin/competitors/route";
import { DELETE as dismissRoute } from "@/app/api/admin/corrections/[id]/route";
import { GET as correctionsRoute } from "@/app/api/admin/corrections/route";
import { GET as problemsRoute } from "@/app/api/admin/devices/problems/route";
import { auth } from "@/auth";
import { db, writeTx } from "@/lib/db";
import { adminUsers, auditLog, competitorCorrections, competitors, devices, events, reservedCodes } from "@/lib/db/schema";
import { ingestEvents } from "@/lib/sync/ingest";
import { resetData } from "./harness";

const EVENT = "1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d";
const noParams = { params: Promise.resolve({}) };

let adminId: string;
let deviceId: string;
let streamId: string;
let seq: number;

const fromDesk = (type: string, payload: Record<string, unknown>) =>
  writeTx((tx) => ingestEvents(tx, deviceId, streamId, [{ id: randomUUID(), seq: ++seq, atMs: 1797664443120, type, payload }]));
const get = async (route: typeof searchRoute, query = "") =>
  (await route(new NextRequest(`http://portal/api/admin/x${query}`), noParams)).json();
const dismiss = (id: string) =>
  dismissRoute(new NextRequest("http://portal/api/admin/corrections/x", { method: "DELETE" }), { params: Promise.resolve({ id }) });
const correction = async (eolCode: string, field: "gender" | "birth") =>
  (await db.select().from(competitorCorrections).where(eq(competitorCorrections.eolCode, eolCode))).find((row) => row.field === field)!;

// The register has Mari, Jüri and (once) Tiit; the desk added 99001 from the reserved list and typed 99002.
beforeEach(async () => {
  await resetData();
  [{ id: adminId }] = await db
    .insert(adminUsers)
    .values({ username: "admin", passwordHash: "x", passwordSalt: "x", displayName: "Anu Admin" })
    .returning();
  [{ id: deviceId }] = await db.insert(devices).values({ name: "Tahvel 1" }).returning();
  streamId = randomUUID();
  seq = 0;
  vi.mocked(auth).mockResolvedValue({ user: { id: adminId }, expires: "" } as never);

  const seen = new Date();
  await writeTx(async (tx) => {
    await tx.insert(competitors).values([
      { eolCode: "100", firstName: "Mari", lastName: "Tamm", gender: "female", birthDate: "1987-04-12", club: "OK Ilves", siCards: ["8001234", "2087654"], sourceFirstSeenAt: seen },
      { eolCode: "101", firstName: "Jüri", lastName: "Õunapuu", gender: "male", birthDate: "1970-01-31", club: "Tammed", sourceFirstSeenAt: seen },
      { eolCode: "102", firstName: "Tiit", lastName: "Tamm", sourceFirstSeenAt: seen, deletedAt: seen },
    ]);
    await tx.insert(events).values({ id: EVENT, name: "Neljapäevak 12", eventDate: "2026-05-14" });
    await tx.insert(reservedCodes).values({ code: "99001" });
  });
  await fromDesk("competitor.corrected", { competitorId: "100", gender: "male", birth: null });
  await fromDesk("competitor.corrected", { competitorId: "101", gender: null, birth: "1971" });
  await fromDesk("competitor.added", { competitorId: "99001", birthYear: 2012, gender: "female", reserved: true });
  await fromDesk("competitor.added", { competitorId: "99002", birthYear: null, gender: null, reserved: false });
  await fromDesk("registration.saved", {
    eventId: EVENT,
    competitorId: "99001",
    courseId: null,
    competitionGroupId: randomUUID(),
    priceCents: 500,
    paidCents: 500,
    paymentMethod: "cash",
    payingGroupId: null,
    voucherId: null,
  });
});

it("searches the directory: every word starts a code, a name or the club", async () => {
  const codes = async (query: string) =>
    ((await get(searchRoute, query)).competitors as Array<{ eolCode: string }>).map((row) => row.eolCode);

  // by last name, first name, code; the person who left the register is not listed
  expect(await codes("")).toEqual(["99001", "99002", "100", "101"]);
  expect(await codes("?q=tam")).toEqual(["100", "101"]);
  expect(await codes("?q=tam+mar")).toEqual(["100"]);
  expect(await codes("?q=%20MARI%20%20tamm%20")).toEqual(["100"]);
  expect(await codes("?q=ok")).toEqual(["100"]);
  expect(await codes("?q=10")).toEqual(["100", "101"]);
  expect(await codes("?q=õun")).toEqual(["101"]);
  expect(await codes("?q=amm")).toEqual([]);
  // nothing in the query is a pattern
  expect(await codes("?q=%25")).toEqual([]);
  expect(await codes("?q=_00")).toEqual([]);

  expect(await get(searchRoute, "?limit=1&offset=2")).toMatchObject({ total: 4, competitors: [{ eolCode: "100" }] });
  expect(await get(searchRoute, "?q=tam&limit=0&offset=-5")).toMatchObject({ total: 2, competitors: [{ eolCode: "100" }] });
  expect((await get(searchRoute, "?limit=100000")).competitors).toHaveLength(4);
});

it("gives the register's values with the open corrections beside them", async () => {
  expect((await get(searchRoute)).competitors).toEqual([
    { eolCode: "99001", firstName: "", lastName: "", gender: null, birthDate: null, club: "", siCards: [], provisional: true, correctedGender: "female", correctedBirth: "2012" },
    { eolCode: "99002", firstName: "", lastName: "", gender: null, birthDate: null, club: "", siCards: [], provisional: true, correctedGender: null, correctedBirth: null },
    { eolCode: "100", firstName: "Mari", lastName: "Tamm", gender: "female", birthDate: "1987-04-12", club: "OK Ilves", siCards: ["8001234", "2087654"], provisional: false, correctedGender: "male", correctedBirth: null },
    { eolCode: "101", firstName: "Jüri", lastName: "Õunapuu", gender: "male", birthDate: "1970-01-31", club: "Tammed", siCards: [], provisional: false, correctedGender: null, correctedBirth: "1971" },
  ]);

  // a correction that is no longer open does not count
  await dismiss((await correction("100", "gender")).id);
  expect((await get(searchRoute, "?q=mari")).competitors[0]).toMatchObject({ gender: "female", correctedGender: null });
});

it("lists open corrections, people new at the desk, and history", async () => {
  const open = (await get(correctionsRoute)).rows;
  expect(open).toMatchObject([
    { eolCode: "100", firstName: "Mari", lastName: "Tamm", field: "gender", value: "male", registerValue: "female", registerChanged: false, status: "open", deviceName: "Tahvel 1", resolvedAt: null },
    { eolCode: "101", field: "birth", value: "1971", registerValue: "1970-01-31", registerChanged: false, status: "open" },
  ]);
  expect((await get(correctionsRoute, "?tab=open")).rows).toEqual(open);

  // the register moved, to a third value
  await writeTx((tx) => tx.update(competitors).set({ birthDate: "1972-01-31" }).where(eq(competitors.eolCode, "101")));
  expect((await get(correctionsRoute)).rows[1]).toMatchObject({ registerValue: "1972-01-31", registerChanged: true });

  expect((await get(correctionsRoute, "?tab=new")).rows).toEqual([
    { eolCode: "99001", gender: "female", birth: "2012", firstEvent: "Neljapäevak 12", reserved: true },
    { eolCode: "99002", gender: null, birth: null, firstEvent: null, reserved: false },
  ]);

  expect((await get(correctionsRoute, "?tab=history")).rows).toEqual([]);
  await dismiss(open[0].id);
  // one the register agreed with on arrival
  await fromDesk("competitor.corrected", { competitorId: "101", gender: "male", birth: null });
  expect((await get(correctionsRoute, "?tab=history")).rows).toMatchObject([
    { eolCode: "101", field: "gender", status: "resolved", resolvedBy: "register" },
    { eolCode: "100", field: "gender", status: "dismissed", resolvedBy: "Anu Admin" },
  ]);
  expect((await get(correctionsRoute)).rows).toMatchObject([{ eolCode: "101", field: "birth" }]);
});

it("dismisses an open correction, once, and tells tablets", async () => {
  const before = await correction("100", "gender");

  expect((await dismiss(before.id)).status).toBe(200);
  const after = await correction("100", "gender");
  expect(after).toMatchObject({ status: "dismissed", resolvedBy: adminId, value: "male" });
  expect(after.resolvedAt).not.toBeNull();
  // the new revision is what sends the deleted row
  expect(after.rev).toBeGreaterThan(before.rev);
  expect(await db.select().from(auditLog)).toMatchObject([
    { actorType: "admin_user", actorId: adminId, action: "correction_dismissed", payload: { correctionId: before.id, eolCode: "100", field: "gender", value: "male" } },
  ]);

  expect((await dismiss(before.id)).status).toBe(404);
  expect((await dismiss(randomUUID())).status).toBe(404);
  expect((await dismiss("1")).status).toBe(404);
  expect(await correction("100", "gender")).toEqual(after);
  expect(await db.select().from(auditLog)).toHaveLength(1);
});

it("lists the events that were stored but not applied, newest first", async () => {
  expect((await get(problemsRoute)).problems).toEqual([]);

  await fromDesk("registration.cancelled", { eventId: EVENT, competitorId: "555" });
  await fromDesk("registration.saved", { eventId: EVENT, competitorId: "556", priceCents: "free" });
  expect((await get(problemsRoute)).problems).toMatchObject([
    { deviceName: "Tahvel 1", type: "registration.saved", status: "failed", payload: { competitorId: "556", priceCents: "free" } },
    { deviceName: "Tahvel 1", type: "registration.cancelled", status: "skipped", note: "No such registration", payload: { eventId: EVENT, competitorId: "555" } },
  ]);
  const [failed] = (await get(problemsRoute)).problems;
  expect(failed.note).toContain("priceCents");
  expect(new Date(failed.receivedAt).getTime()).toBeGreaterThan(Date.now() - 60_000);
});
