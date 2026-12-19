import { randomUUID } from "node:crypto";
import { and, eq, isNull } from "drizzle-orm";
import { NextRequest } from "next/server";
import { beforeEach, expect, it, vi } from "vitest";
import { POST as memberVouchers, DELETE as removeMemberVoucher } from "@/app/api/admin/payment-groups/[paymentGroupId]/competitors/[competitorId]/vouchers/route";
import { DELETE as removeMember, PATCH as patchMember } from "@/app/api/admin/payment-groups/[paymentGroupId]/competitors/[competitorId]/route";
import { POST as importFile } from "@/app/api/admin/payment-groups/[paymentGroupId]/import/route";
import { DELETE as removeGroup, GET as readGroup, PUT as saveGroup } from "@/app/api/admin/payment-groups/[paymentGroupId]/route";
import { POST as newGroup } from "@/app/api/admin/payment-groups/route";
import { auth } from "@/auth";
import { db, writeTx } from "@/lib/db";
import {
  adminUsers,
  competitors,
  devices,
  events,
  mapPreferences,
  paymentGroupMembers,
  paymentGroups,
  registrations,
  reservedCodes,
  vouchers,
} from "@/lib/db/schema";
import { importMapPreferences, listMapPreferences, saveMapPreference, updateMapPreference } from "@/lib/map-preferences";
import {
  addMember,
  attachVoucher,
  createGroup,
  deleteGroup,
  getGroup,
  giveVouchers,
  importMembers,
  listGroups,
  parseGroupInput,
  removeMembers,
  removeUnusedVoucher,
  setMemberPrice,
  updateGroup,
} from "@/lib/payment-groups";
import { addReservedCodes, listReservedCodes, removeReservedCode } from "@/lib/reserved-codes";
import { changesSince, syncHeads } from "@/lib/sync/changes";
import { resetData } from "./harness";

let adminId: string;
let deviceId: string;
let eventId: string;
let laterEventId: string;
let groupId: string;

beforeEach(async () => {
  await resetData();
  await writeTx(async (tx) => {
    [{ id: adminId }] = await tx
      .insert(adminUsers)
      .values({ username: "ergo", passwordHash: "x", passwordSalt: "x", displayName: "Ergo" })
      .returning();
    [{ id: deviceId }] = await tx.insert(devices).values({ name: "Tahvel 1" }).returning();
    [{ id: eventId }, { id: laterEventId }] = await tx
      .insert(events)
      .values([
        { name: "Neljapäevak 50", eventDate: "2026-12-12" },
        { name: "Neljapäevak 51", eventDate: "2026-12-19" },
      ])
      .returning();
    await tx.insert(competitors).values([
      { eolCode: "100", firstName: "Mari", lastName: "Maasikas", club: "OK Ilves" },
      { eolCode: "101", firstName: "Jüri", lastName: "Jõgi" },
      { eolCode: "102", firstName: "Õie", lastName: "Aas" },
    ]);
    groupId = await createGroup(tx, group({ name: "Kool nr 7", usesVouchers: true, priceOverrideCents: 0 }));
  });
});

const group = (fields: Record<string, unknown>) => parseGroupInput(fields)!;

const register = (event: string, eolCode: string, fields: Partial<typeof registrations.$inferInsert> = {}) =>
  writeTx((tx) =>
    tx.insert(registrations).values({
      eventId: event,
      eolCode,
      competitionGroupId: randomUUID(),
      priceCents: 1000,
      paidCents: 0,
      paymentMethod: "other",
      paymentGroupId: groupId,
      deviceId,
      registeredAt: new Date(),
      changedAt: new Date(),
      lastDeviceEventPosition: 1,
      ...fields,
    }),
  );

const member = async (eolCode: string, paymentGroupId = groupId) =>
  (await getGroup(db, paymentGroupId))!.competitors.find((competitor) => competitor.eolCode === eolCode);

// what tablets have to download: the newest revision of each lane, and the rows changed since one
const heads = async () => (await syncHeads(db)).heads;
const changedSince = async (rev: number) => (await changesSince(db, "core", rev, 1000)).rows.map((row) => row.c);

it("validates a group and keeps an auto group free of prices and vouchers", () => {
  expect(parseGroupInput({ name: " Klubi ", colorHex: "#ff00aa", priceOverrideCents: 350, usesVouchers: true, sortOrder: 2 })).toEqual({
    name: "Klubi",
    colorHex: "#FF00AA",
    priceOverrideCents: 350,
    autoFromRegistrations: false,
    usesVouchers: true,
    sortOrder: 2,
  });
  expect(parseGroupInput({ name: "Kõik", autoFromRegistrations: true, usesVouchers: true, priceOverrideCents: 100 })).toMatchObject({
    colorHex: null,
    priceOverrideCents: null,
    autoFromRegistrations: true,
    usesVouchers: false,
  });
  for (const bad of [null, {}, { name: " " }, { name: "A", colorHex: "red" }, { name: "A", priceOverrideCents: 3.5 }, { name: "A", priceOverrideCents: -1 }]) {
    expect(parseGroupInput(bad)).toBeNull();
  }
});

it("gives N vouchers, one more, and removes an unused one", async () => {
  // someone who is not yet listed becomes a member
  expect(await member("100")).toBeUndefined();
  expect(await writeTx((tx) => giveVouchers(tx, groupId, "100", 3, "kevad", adminId))).toHaveLength(3);
  expect(await member("100")).toMatchObject({ firstName: "Mari", club: "OK Ilves", vouchersLeft: 3, vouchersUsed: 0 });

  await writeTx((tx) => giveVouchers(tx, groupId, "100", 1, null, adminId));
  const four = (await member("100"))!;
  expect(four.vouchersLeft).toBe(4);
  expect(four.vouchers.map((voucher) => voucher.note)).toEqual(["kevad", "kevad", "kevad", null]);

  // the newest unused one goes, as a soft delete
  expect(await writeTx((tx) => removeUnusedVoucher(tx, groupId, "100"))).toBe(true);
  expect((await member("100"))!.vouchers.map((voucher) => voucher.note)).toEqual(["kevad", "kevad", "kevad"]);
  expect(await db.select().from(vouchers)).toHaveLength(4);

  // a group without vouchers gives none
  const plain = await writeTx((tx) => createGroup(tx, group({ name: "Klubi" })));
  expect(await writeTx((tx) => giveVouchers(tx, plain, "100", 1, null, adminId))).toBeNull();
  expect(await writeTx((tx) => giveVouchers(tx, randomUUID(), "100", 1, null, adminId))).toBeNull();
});

it("never removes a used voucher, shows the event that used it, and frees it when the registration is cancelled", async () => {
  const [voucherId] = (await writeTx((tx) => giveVouchers(tx, groupId, "100", 1, null, adminId)))!;
  await register(eventId, "100", { voucherId });

  const used = (await member("100"))!;
  expect(used).toMatchObject({ vouchersLeft: 0, vouchersUsed: 1 });
  expect(used.vouchers).toMatchObject([{ id: voucherId, usedBy: [{ eventName: "Neljapäevak 50", eventDate: "2026-12-12" }] }]);
  expect(await writeTx((tx) => removeUnusedVoucher(tx, groupId, "100"))).toBe(false);
  expect((await db.select().from(vouchers))[0].deletedAt).toBeNull();

  await writeTx((tx) => tx.update(registrations).set({ cancelledAt: new Date() }).where(eq(registrations.eolCode, "100")));
  expect(await member("100")).toMatchObject({ vouchersLeft: 1, vouchersUsed: 0, vouchers: [{ id: voucherId, usedBy: [] }] });
  expect(await writeTx((tx) => removeUnusedVoucher(tx, groupId, "100"))).toBe(true);
});

it("removes a member with their unused vouchers and keeps the used ones", async () => {
  const [usedId, unusedId] = (await writeTx((tx) => giveVouchers(tx, groupId, "100", 2, null, adminId)))!;
  await writeTx((tx) => giveVouchers(tx, groupId, "101", 1, null, adminId));
  await writeTx((tx) => setMemberPrice(tx, groupId, "100", 250));
  await register(eventId, "100", { voucherId: usedId });

  expect(await writeTx((tx) => removeMembers(tx, groupId, ["100"]))).toBe(1);
  expect(await member("100")).toBeUndefined();
  const rows = await db.select().from(vouchers);
  expect(rows.find((voucher) => voucher.id === usedId)!.deletedAt).toBeNull();
  expect(rows.find((voucher) => voucher.id === unusedId)!.deletedAt).not.toBeNull();
  // nobody else is touched, and a second removal finds nobody
  expect(await member("101")).toMatchObject({ vouchersLeft: 1 });
  expect(await writeTx((tx) => removeMembers(tx, groupId, ["100"]))).toBe(0);

  // back in the group: the history is there, the price of their own is not
  expect(await writeTx((tx) => addMember(tx, groupId, "100"))).toBe(true);
  expect(await member("100")).toMatchObject({ priceOverrideCents: null, vouchersLeft: 0, vouchersUsed: 1 });
  expect(await writeTx((tx) => setMemberPrice(tx, groupId, "999", 100))).toBe(false);
});

it("lists what is to settle and attaches a new voucher to a registration", async () => {
  const [mine, shared] = (await writeTx((tx) => giveVouchers(tx, groupId, "100", 2, null, adminId)))!;
  const [removed] = (await writeTx((tx) => giveVouchers(tx, groupId, "101", 1, null, adminId)))!;
  await writeTx((tx) => removeUnusedVoucher(tx, groupId, "101"));

  await register(eventId, "100", { voucherId: mine }); // in order
  await register(eventId, "102"); // staff took their word
  await register(eventId, "101", { voucherId: removed }); // names a removed voucher
  await register(laterEventId, "101", { voucherId: randomUUID() }); // names a voucher nobody knows
  await register(laterEventId, "100", { voucherId: shared }); // two registrations, one voucher
  await register(laterEventId, "102", { voucherId: shared });
  await register(laterEventId, "555", { cancelledAt: new Date() }); // cancelled: nothing to settle
  await register(eventId, "556", { paymentGroupId: randomUUID() }); // another group's

  const open = (await getGroup(db, groupId))!.toSettle;
  expect(open.map((row) => [row.eventName, row.eolCode, row.problem])).toEqual([
    ["Neljapäevak 50", "102", "noVoucher"],
    ["Neljapäevak 50", "101", "unknownVoucher"],
    ["Neljapäevak 51", "102", "sharedVoucher"],
    ["Neljapäevak 51", "101", "unknownVoucher"],
    ["Neljapäevak 51", "100", "sharedVoucher"],
  ]);
  expect(open[0]).toMatchObject({ eventId, eventDate: "2026-12-12", firstName: "Õie", lastName: "Aas" });

  // 102 was not a member: the voucher makes them one, and it is used at once
  expect(await writeTx((tx) => attachVoucher(tx, groupId, "102", eventId, adminId))).toBe(true);
  const [settled] = await db
    .select()
    .from(registrations)
    .where(and(eq(registrations.eventId, eventId), eq(registrations.eolCode, "102")));
  expect(await member("102")).toMatchObject({ vouchersLeft: 0, vouchersUsed: 1, vouchers: [{ id: settled.voucherId }] });

  // settling one of two registrations that share a voucher settles both
  expect(await writeTx((tx) => attachVoucher(tx, groupId, "102", laterEventId, adminId))).toBe(true);
  expect((await getGroup(db, groupId))!.toSettle.map((row) => [row.eolCode, row.problem])).toEqual([
    ["101", "unknownVoucher"],
    ["101", "unknownVoucher"],
  ]);

  // nothing to settle: a registration in order, one that does not exist
  const before = await heads();
  expect(await writeTx((tx) => attachVoucher(tx, groupId, "100", eventId, adminId))).toBe(false);
  expect(await writeTx((tx) => attachVoucher(tx, groupId, "102", eventId, adminId))).toBe(false);
  expect(await writeTx((tx) => attachVoucher(tx, groupId, "555", eventId, adminId))).toBe(false);
  expect(await heads()).toEqual(before);
});

it("imports members as a difference", async () => {
  const plain = await writeTx((tx) => createGroup(tx, group({ name: "Klubi" })));
  const run = (csv: string, paymentGroupId = plain) => writeTx((tx) => importMembers(tx, paymentGroupId, csv, "import", adminId));
  const members = async (paymentGroupId = plain) =>
    (await getGroup(db, paymentGroupId))!.competitors.map((competitor) => [competitor.eolCode, competitor.priceOverrideCents]);

  expect(await run("100;5.50\r\n101\n\n100;9\n")).toEqual({ imported: 2, vouchersGiven: 0 });
  expect(await members()).toEqual([
    ["101", null],
    ["100", 550],
  ]);

  // the same file again: no row changes, so tablets are sent nothing
  const before = await heads();
  expect(await run("100;5.50\r\n101\n\n100;9\n")).toEqual({ imported: 2, vouchersGiven: 0 });
  expect(await heads()).toEqual(before);

  // one price changed, one member left out, one new: three rows for the tablets
  await run("100,6\n102");
  expect(await members()).toEqual([
    ["102", null],
    ["100", 600],
  ]);
  expect(await changedSince(before.core)).toEqual(["groupMember", "groupMember", "groupMember"]);
  const after = await heads();

  // unknown codes are reported and nothing is changed
  expect(await run("100\n999\n998")).toEqual({ error: "unknown_eol", notFound: ["999", "998"] });
  expect(await run("100;abc")).toEqual({ error: "invalid_csv" });
  expect(await run(" \n")).toEqual({ error: "invalid_csv" });
  expect(await run("100", randomUUID())).toEqual({ error: "not_found" });
  expect(await heads()).toEqual(after);
});

it("imports a voucher group's members with the vouchers to give", async () => {
  const run = (csv: string) => writeTx((tx) => importMembers(tx, groupId, csv, "sügis", adminId));
  await writeTx((tx) => giveVouchers(tx, groupId, "102", 2, null, adminId));
  await writeTx((tx) => setMemberPrice(tx, groupId, "102", 300));
  const [usedId] = (await writeTx((tx) => giveVouchers(tx, groupId, "101", 2, null, adminId)))!;
  await register(eventId, "101", { voucherId: usedId });

  // 100 is new and gets two; 102 stays as it is; 101 is left out
  expect(await run("100;2\n102")).toEqual({ imported: 2, vouchersGiven: 2 });
  expect(await member("100")).toMatchObject({ vouchersLeft: 2, vouchers: [{ note: "sügis" }, { note: "sügis" }] });
  expect(await member("102")).toMatchObject({ priceOverrideCents: 300, vouchersLeft: 2 });
  expect(await member("101")).toBeUndefined();
  // 101's unused voucher went with them, the used one is history
  expect((await db.select().from(vouchers).where(eq(vouchers.eolCode, "101"))).map((voucher) => voucher.deletedAt === null).sort()).toEqual([false, true]);

  // the member list again, giving nothing: silent
  const before = await heads();
  expect(await run("100\n102;0")).toEqual({ imported: 2, vouchersGiven: 0 });
  expect(await heads()).toEqual(before);

  // a number in the file is given on top of what they have
  expect(await run("100;1\n102")).toEqual({ imported: 2, vouchersGiven: 1 });
  expect(await member("100")).toMatchObject({ vouchersLeft: 3 });
  expect(await run("100;1.5")).toEqual({ error: "invalid_csv" });
  expect(await run("100;101")).toEqual({ error: "invalid_csv" });
});

it("soft-deletes a group with its members and unused vouchers", async () => {
  const [usedId] = (await writeTx((tx) => giveVouchers(tx, groupId, "100", 2, null, adminId)))!;
  await register(eventId, "100", { voucherId: usedId });
  const plain = await writeTx((tx) => createGroup(tx, group({ name: "Klubi", sortOrder: 5 })));
  await writeTx((tx) => addMember(tx, plain, "101"));
  expect((await listGroups(db)).map((row) => [row.name, row.competitorsCount, row.usesVouchers])).toEqual([
    ["Klubi", 1, false],
    ["Kool nr 7", 1, true],
  ]);

  expect(await writeTx((tx) => deleteGroup(tx, groupId))).toBe(true);
  expect(await getGroup(db, groupId)).toBeNull();
  expect((await listGroups(db)).map((row) => row.name)).toEqual(["Klubi"]);
  // nothing is deleted from the tables: tablets are told through deleted_at
  expect((await db.select().from(paymentGroups).where(eq(paymentGroups.id, groupId)))[0].deletedAt).not.toBeNull();
  expect((await db.select().from(paymentGroupMembers).where(eq(paymentGroupMembers.paymentGroupId, groupId)))[0].deletedAt).not.toBeNull();
  const rows = await db.select().from(vouchers);
  expect(rows.map((voucher) => [voucher.id === usedId, voucher.deletedAt === null]).sort()).toEqual([
    [false, false],
    [true, true],
  ]);

  // gone means gone for every write
  expect(await writeTx((tx) => deleteGroup(tx, groupId))).toBe(false);
  expect(await writeTx((tx) => updateGroup(tx, groupId, group({ name: "Uus" })))).toBe(false);
  expect(await writeTx((tx) => addMember(tx, groupId, "101"))).toBe(false);
  expect(await writeTx((tx) => giveVouchers(tx, groupId, "101", 1, null, adminId))).toBeNull();
  expect(await member("101", plain)).toBeDefined();
});

it("counts an auto group from the registrations and gives it no members", async () => {
  const auto = await writeTx((tx) => createGroup(tx, group({ name: "Kõik" })));
  await writeTx((tx) => addMember(tx, auto, "100"));
  await register(eventId, "100", { paymentGroupId: null });
  await register(laterEventId, "100", { paymentGroupId: null });
  await register(eventId, "101", { paymentGroupId: null, cancelledAt: new Date() });

  // switching to auto drops the members it had
  expect(await writeTx((tx) => updateGroup(tx, auto, group({ name: "Kõik", autoFromRegistrations: true })))).toBe(true);
  expect(await getGroup(db, auto)).toMatchObject({ autoFromRegistrations: true, competitorsCount: 1, competitors: [] });
  expect((await listGroups(db)).find((row) => row.paymentGroupId === auto)!.competitorsCount).toBe(1);
  expect(await writeTx((tx) => addMember(tx, auto, "101"))).toBe(false);
  expect(await writeTx((tx) => importMembers(tx, auto, "101", null, adminId))).toEqual({ error: "not_found" });
  expect(await db.select().from(paymentGroupMembers).where(isNull(paymentGroupMembers.deletedAt))).toEqual([]);
});

it("keeps map preferences by EOL code and imports them as a difference", async () => {
  await writeTx((tx) => saveMapPreference(tx, "100", "", false));
  expect(await writeTx((tx) => updateMapPreference(tx, "100", { courseName: "Pikk", waterproofMap: true }))).toBe(true);
  expect(await writeTx((tx) => updateMapPreference(tx, "101", { courseName: "Pikk" }))).toBe(false);
  expect(await listMapPreferences(db)).toEqual([
    { eolCode: "100", courseName: "Pikk", waterproofMap: true, firstName: "Mari", lastName: "Maasikas", club: "OK Ilves" },
  ]);

  // removed softly, and added again onto the same row
  expect(await writeTx((tx) => updateMapPreference(tx, "100", { deletedAt: new Date() }))).toBe(true);
  expect(await listMapPreferences(db)).toEqual([]);
  expect(await writeTx((tx) => updateMapPreference(tx, "100", { deletedAt: new Date() }))).toBe(false);
  await writeTx((tx) => saveMapPreference(tx, "100", "Lühike", false));
  expect(await db.select().from(mapPreferences)).toMatchObject([{ eolCode: "100", courseName: "Lühike", deletedAt: null }]);

  const run = (csv: string) => writeTx((tx) => importMapPreferences(tx, csv));
  const list = async () => (await listMapPreferences(db)).map((row) => [row.eolCode, row.courseName, row.waterproofMap]);
  expect(await run("101;Pikk;1\n102,Keskmine,TRUE\n101;Muu")).toEqual({ imported: 2 });
  expect(await list()).toEqual([
    ["102", "Keskmine", true],
    ["101", "Pikk", true],
  ]);

  const before = await heads();
  await run("101;Pikk;1\n102,Keskmine,TRUE");
  expect(await heads()).toEqual(before);

  // one changed, one left out, one back: three rows for the tablets
  await run("101;Pikk;0\n100;Lühike");
  expect(await list()).toEqual([
    ["101", "Pikk", false],
    ["100", "Lühike", false],
  ]);
  expect(await changedSince(before.core)).toEqual(["mapPreference", "mapPreference", "mapPreference"]);
  const after = await heads();

  expect(await run("101;Pikk\n999;Pikk")).toEqual({ error: "unknown_eol", notFound: ["999"] });
  expect(await run("101")).toEqual({ error: "invalid_csv" });
  expect(await heads()).toEqual(after);
});

it("lists reserved codes with who claimed them, and removes them softly", async () => {
  expect(await writeTx((tx) => addReservedCodes(tx, ["99002", "99001", "99002"]))).toEqual(["99002", "99001"]);
  expect(await writeTx((tx) => addReservedCodes(tx, ["99001", "99003"]))).toEqual(["99003"]);
  await writeTx(async (tx) => {
    await tx.insert(competitors).values({ eolCode: "99001", firstName: "Uus", lastName: "Tulija" });
    await tx.update(reservedCodes).set({ claimedAt: new Date("2026-12-19T10:00:00Z"), claimedByDevice: deviceId }).where(eq(reservedCodes.code, "99001"));
  });
  expect(await listReservedCodes(db)).toEqual([
    { code: "99001", claimedAt: new Date("2026-12-19T10:00:00Z"), deviceName: "Tahvel 1", firstName: "Uus", lastName: "Tulija" },
    { code: "99002", claimedAt: null, deviceName: null, firstName: null, lastName: null },
    { code: "99003", claimedAt: null, deviceName: null, firstName: null, lastName: null },
  ]);

  expect(await writeTx((tx) => removeReservedCode(tx, "99001"))).toBe(true);
  expect(await writeTx((tx) => removeReservedCode(tx, "99001"))).toBe(false);
  expect((await listReservedCodes(db)).map((row) => row.code)).toEqual(["99002", "99003"]);
  expect(await db.select().from(reservedCodes)).toHaveLength(3);

  // added again: the same row comes back, still claimed
  expect(await writeTx((tx) => addReservedCodes(tx, ["99001"]))).toEqual(["99001"]);
  expect((await listReservedCodes(db))[0]).toMatchObject({ code: "99001", deviceName: "Tahvel 1" });
});

it("serves groups, members and vouchers over the admin API", async () => {
  vi.mocked(auth).mockResolvedValue({ user: { id: adminId }, expires: "" } as never);
  const request = (method: string, body?: unknown) =>
    new NextRequest("http://portal/api/admin/payment-groups", {
      method,
      body: body === undefined || body instanceof FormData ? (body as FormData | undefined) : JSON.stringify(body),
    });
  const at = <P>(params: P) => ({ params: Promise.resolve(params) });
  const noParams = at({} as Record<string, never>);

  expect((await newGroup(request("POST", { name: "", priceOverrideCents: 100 }), noParams)).status).toBe(400);
  expect((await newGroup(request("POST", { name: "Kool", priceOverrideCents: 1.5 }), noParams)).status).toBe(400);
  const created = await newGroup(request("POST", { name: "Kool", priceOverrideCents: 150, usesVouchers: true }), noParams);
  expect(created.status).toBe(201);
  const { paymentGroupId } = await created.json();
  const mari = at({ paymentGroupId, competitorId: "100" });

  for (const bad of [{ count: 0 }, { count: 101 }, { count: 1.5 }, { count: "2" }, { eventId: "x" }]) {
    expect((await memberVouchers(request("POST", bad), mari)).status, JSON.stringify(bad)).toBe(400);
  }
  expect((await memberVouchers(request("POST", { count: 2, note: " kevad " }), mari)).status).toBe(201);
  expect((await memberVouchers(request("POST", {}), mari)).status).toBe(201);
  expect((await removeMemberVoucher(request("DELETE"), mari)).status).toBe(200);
  expect((await patchMember(request("PATCH", { priceOverrideCents: "5" }), mari)).status).toBe(400);
  expect((await patchMember(request("PATCH", { priceOverrideCents: 500 }), mari)).status).toBe(200);

  // a registration without a voucher is settled through the same route
  await register(eventId, "101", { paymentGroupId });
  const juri = at({ paymentGroupId, competitorId: "101" });
  expect((await memberVouchers(request("POST", { eventId: laterEventId }), juri)).status).toBe(404);
  expect((await memberVouchers(request("POST", { eventId }), juri)).status).toBe(201);

  const file = new FormData();
  file.set("file", new File(["100\n101\n102;3\n"], "members.csv"));
  file.set("note", "sügis");
  const imported = await importFile(request("POST", file), at({ paymentGroupId }));
  expect(await imported.json()).toEqual({ ok: true, imported: 3, vouchersGiven: 3 });
  file.set("file", new File(["100\n999"], "members.csv"));
  const refused = await importFile(request("POST", file), at({ paymentGroupId }));
  expect([refused.status, await refused.json()]).toEqual([400, { error: "unknown_eol", notFound: ["999"] }]);

  const { paymentGroup } = await (await readGroup(request("GET"), at({ paymentGroupId }))).json();
  expect(paymentGroup).toMatchObject({ name: "Kool", priceOverrideCents: 150, usesVouchers: true, competitorsCount: 3, toSettle: [] });
  expect(paymentGroup.competitors.map((row: Record<string, unknown>) => [row.eolCode, row.priceOverrideCents, row.vouchersLeft, row.vouchersUsed])).toEqual([
    ["102", null, 3, 0],
    ["101", null, 0, 1],
    ["100", 500, 2, 0],
  ]);
  expect(paymentGroup.competitors[2].vouchers).toMatchObject([{ note: "kevad", usedBy: [] }, { note: "kevad", usedBy: [] }]);
  expect(paymentGroup.competitors[1].vouchers).toMatchObject([{ usedBy: [{ eventName: "Neljapäevak 50", eventDate: "2026-12-12" }] }]);

  // a used voucher stays: nothing unused to remove, and removing the member keeps it
  expect((await removeMemberVoucher(request("DELETE"), juri)).status).toBe(409);
  expect((await removeMember(request("DELETE"), juri)).status).toBe(200);
  expect((await removeMember(request("DELETE"), juri)).status).toBe(404);

  expect((await saveGroup(request("PUT", { name: "Kool 2", usesVouchers: true }), at({ paymentGroupId }))).status).toBe(200);
  expect((await removeGroup(request("DELETE"), at({ paymentGroupId }))).status).toBe(200);
  for (const gone of [paymentGroupId, "not-a-uuid"]) {
    expect((await readGroup(request("GET"), at({ paymentGroupId: gone }))).status).toBe(404);
    expect((await memberVouchers(request("POST", {}), at({ paymentGroupId: gone, competitorId: "100" }))).status).toBe(404);
  }
  vi.mocked(auth).mockResolvedValue(null as never);
});
