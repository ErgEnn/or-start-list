import { eq } from "drizzle-orm";
import { beforeEach, expect, it } from "vitest";
import { db, writeTx } from "@/lib/db";
import {
  competitionGroups,
  competitorCorrections,
  competitors,
  courses,
  devices,
  events,
  infoPages,
  mapPreferences,
  paymentGroupMembers,
  paymentGroups,
  registrations,
  reservedCodes,
  syncMeta,
  vouchers,
} from "@/lib/db/schema";
import { changesSince, lanes, syncHeads } from "@/lib/sync/changes";
import { changesResponseSchema, type Lane } from "@/lib/sync/protocol";
import { resetData } from "./harness";

beforeEach(resetData);

const doc = { type: "doc", content: [{ type: "paragraph", content: [{ type: "text", text: "Tere" }] }] };

// one row of everything a tablet downloads
async function seed() {
  return writeTx(async (tx) => {
    const [device] = await tx.insert(devices).values({ name: "Tahvel 1" }).returning();
    const [event] = await tx.insert(events).values({ name: "Neljapäevak 51", eventDate: "2026-12-19" }).returning();
    const [course] = await tx
      .insert(courses)
      .values({ eventId: event.id, name: "Lühike", lengthM: 2400, sortOrder: 1 })
      .returning();
    const [group] = await tx
      .insert(competitionGroups)
      .values({ name: "N21", gender: "female", minBirthYear: 1987, maxBirthYear: 2005, priceCents: 1200 })
      .returning();
    const [payer] = await tx
      .insert(paymentGroups)
      .values({ name: "Kool nr 7", colorHex: "#1D4ED8", priceOverrideCents: 0, sortOrder: 10, usesVouchers: true })
      .returning();
    await tx.insert(paymentGroupMembers).values({ paymentGroupId: payer.id, eolCode: "10452", priceOverrideCents: 650 });
    const [voucher] = await tx.insert(vouchers).values({ paymentGroupId: payer.id, eolCode: "10452" }).returning();
    await tx.insert(mapPreferences).values({ eolCode: "10452", courseName: "Lühike", waterproofMap: true });
    await tx.insert(reservedCodes).values({ code: "99001" });
    const [page] = await tx.insert(infoPages).values({ title: "Hinnakiri", sortOrder: 1, doc }).returning();
    await tx.insert(competitors).values({
      eolCode: "10452",
      firstName: "Mari",
      lastName: "Tamm",
      gender: "female",
      birthDate: "1987-04-12",
      club: "OK Ilves",
      siCards: ["8123456", "2054321"],
      sourceFirstSeenAt: new Date(),
    });
    await tx.insert(competitors).values({ eolCode: "99001" });
    await tx
      .insert(competitorCorrections)
      .values({ eolCode: "10452", field: "birth", value: "1987", correctedAt: new Date() });
    await tx.insert(registrations).values({
      eventId: event.id,
      eolCode: "10452",
      courseId: null,
      competitionGroupId: group.id,
      priceCents: 1200,
      paidCents: 650,
      paymentMethod: "other",
      paymentGroupId: payer.id,
      voucherId: voucher.id,
      deviceId: device.id,
      registeredAt: new Date(1797664443120),
      changedAt: new Date(1797664443120),
      lastDeviceEventPosition: 1,
    });
    return { event, course, group, payer, voucher, page };
  });
}

// what a tablet would make of the page: it must parse, and hold no field the protocol does not name
async function download(lane: Lane, since = 0, limit = 1000) {
  const response = await changesSince(db, lane, since, limit);
  expect(changesResponseSchema.parse(response)).toEqual(response);
  for (const row of response.rows) {
    expect(lanes[lane].map((collection) => collection.c)).toContain(row.c);
  }
  return response;
}

const bodies = (rows: { c: string; del: boolean; body: unknown }[]) =>
  Object.fromEntries(rows.map((row) => [row.c, { del: row.del, ...(row.body as object) }]));

it("sends every collection of the core lane with the protocol's fields", async () => {
  const { event, course, group, payer, voucher, page } = await seed();
  const response = await download("core");
  expect(response).toMatchObject({ more: false, remaining: 0, next: response.rows.at(-1)!.rev });
  expect(bodies(response.rows)).toEqual({
    event: { del: false, id: event.id, name: "Neljapäevak 51", date: "2026-12-19" },
    course: { del: false, id: course.id, eventId: event.id, name: "Lühike", lengthM: 2400, points: null, sortOrder: 1 },
    competitionGroup: {
      del: false,
      id: group.id,
      name: "N21",
      gender: "female",
      minBirthYear: 1987,
      maxBirthYear: 2005,
      priceCents: 1200,
    },
    paymentGroup: {
      del: false,
      id: payer.id,
      name: "Kool nr 7",
      color: "#1D4ED8",
      priceOverrideCents: 0,
      sortOrder: 10,
      autoFromRegistrations: false,
      usesVouchers: true,
    },
    groupMember: { del: false, paymentGroupId: payer.id, competitorId: "10452", priceOverrideCents: 650 },
    voucher: { del: false, id: voucher.id, paymentGroupId: payer.id, competitorId: "10452" },
    mapPreference: { del: false, competitorId: "10452", courseName: "Lühike", waterproofMap: true },
    reservedCode: { del: false, code: "99001", claimed: false },
    infoPage: { del: false, id: page.id, title: "Hinnakiri", sortOrder: 1, doc },
    correction: { del: false, competitorId: "10452", field: "birth", value: "1987" },
  });
});

it("sends registrations and competitors in their own lanes", async () => {
  const { event, group, payer, voucher } = await seed();
  const registrationRows = (await download("registrations")).rows;
  expect(registrationRows.map((row) => row.body)).toEqual([
    {
      eventId: event.id,
      competitorId: "10452",
      courseId: null,
      competitionGroupId: group.id,
      priceCents: 1200,
      paidCents: 650,
      paymentMethod: "other",
      payingGroupId: payer.id,
      voucherId: voucher.id,
      cancelled: false,
      changedAtMs: 1797664443120,
    },
  ]);

  // a cancelled registration is still a row
  await writeTx((tx) => tx.update(registrations).set({ cancelledAt: new Date() }));
  const [cancelled] = (await download("registrations", registrationRows[0].rev)).rows;
  expect(cancelled).toMatchObject({ del: false, body: { cancelled: true } });

  expect((await download("directory")).rows.map((row) => row.body)).toEqual([
    {
      id: "10452",
      firstName: "Mari",
      lastName: "Tamm",
      gender: "female",
      birth: "1987-04-12",
      club: "OK Ilves",
      siCards: ["8123456", "2054321"],
      provisional: false,
    },
    { id: "99001", firstName: "", lastName: "", gender: null, birth: null, club: "", siCards: [], provisional: true },
  ]);
});

it("sends a deleted row with its body, except to a tablet starting from nothing", async () => {
  const { course, voucher } = await seed();
  const cursor = (await download("core")).next;

  await writeTx(async (tx) => {
    await tx.update(courses).set({ deletedAt: new Date() }).where(eq(courses.id, course.id));
    await tx.update(vouchers).set({ deletedAt: new Date() }).where(eq(vouchers.id, voucher.id));
    await tx.update(competitorCorrections).set({ status: "dismissed" });
    await tx.update(reservedCodes).set({ claimedAt: new Date() });
    await tx.update(competitors).set({ deletedAt: new Date() }).where(eq(competitors.eolCode, "10452"));
  });

  const changed = bodies((await download("core", cursor)).rows);
  expect(Object.keys(changed).sort()).toEqual(["correction", "course", "reservedCode", "voucher"]);
  expect(changed.course).toMatchObject({ del: true, id: course.id, name: "Lühike" });
  expect(changed.voucher).toMatchObject({ del: true, id: voucher.id });
  expect(changed.correction).toMatchObject({ del: true, competitorId: "10452", field: "birth" });
  expect(changed.reservedCode).toEqual({ del: false, code: "99001", claimed: true });
  expect((await download("directory", cursor)).rows).toMatchObject([{ del: true, body: { id: "10452", lastName: "Tamm" } }]);

  const fresh = await download("core");
  expect(fresh.rows.some((row) => row.del)).toBe(false);
  expect(Object.keys(bodies(fresh.rows))).not.toContain("course");
  expect(fresh.remaining).toBe(0);
  expect((await download("directory")).rows.map((row) => (row.body as { id: string }).id)).toEqual(["99001"]);
});

it("reports each lane's newest revision", async () => {
  expect((await syncHeads(db)).heads).toEqual({ core: 0, registrations: 0, directory: 0 });
  await seed();
  const { epoch, heads } = await syncHeads(db);
  expect(heads.core).toBe((await download("core")).next);
  expect(heads.registrations).toBe((await download("registrations")).next);
  expect(heads.directory).toBe((await download("directory")).next);
  expect(epoch).toBe((await download("core")).epoch);
});

it("changes the epoch only when a cursor is ahead of every revision it ever gave out", async () => {
  await seed();
  const { epoch, next } = await download("directory");
  // lanes share one counter, so another lane's cursor can be above this lane's newest row
  const newest = Math.max(next, (await download("core")).next, (await download("registrations")).next);
  expect((await download("directory", newest)).epoch).toBe(epoch);

  const reset = await download("directory", newest + 1000);
  expect(reset.epoch).not.toBe(epoch);
  expect(reset).toMatchObject({ rows: [], next: newest + 1000, more: false, remaining: 0 });
  expect((await db.select().from(syncMeta))[0].epoch).toBe(reset.epoch);
  expect((await download("directory")).epoch).toBe(reset.epoch);
});
