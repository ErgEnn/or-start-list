import { randomUUID } from "node:crypto";
import { asc, eq } from "drizzle-orm";
import { NextRequest } from "next/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { DELETE as deleteRoute, GET as getRoute } from "@/app/api/admin/events/[eventId]/route";
import { GET as liveRoute } from "@/app/api/live/route";
import { auth } from "@/auth";
import { db, writeTx } from "@/lib/db";
import {
  adminUsers,
  auditLog,
  competitionGroups,
  competitors,
  courses,
  devices,
  events,
  paymentGroups,
  registrations,
} from "@/lib/db/schema";
import {
  createEvent,
  deleteEvent,
  eventRegistrations,
  getEvent,
  listCourses,
  listEvents,
  liveCount,
  parseEventInput,
  restoreEvent,
  saveCourses,
} from "@/lib/events";
import { uniqueSheetNames } from "@/lib/sheet-names";
import { resetData } from "./harness";

let adminId: string;
let deviceId: string;

beforeEach(async () => {
  await resetData();
  [{ id: adminId }] = await db
    .insert(adminUsers)
    .values({ username: "admin", passwordHash: "x", passwordSalt: "x", displayName: "Admin" })
    .returning();
  [{ id: deviceId }] = await db.insert(devices).values({ name: "Tahvel 1" }).returning();
});
afterEach(() => {
  vi.restoreAllMocks();
  vi.mocked(auth).mockResolvedValue(null as never);
});

const newEvent = (name: string, eventDate: string) => writeTx((tx) => createEvent(tx, { name, eventDate }));

function register(eventId: string, eolCode: string, values: Partial<typeof registrations.$inferInsert> = {}) {
  return writeTx((tx) =>
    tx.insert(registrations).values({
      eventId,
      eolCode,
      competitionGroupId: randomUUID(),
      priceCents: 1200,
      paidCents: 1200,
      paymentMethod: "cash",
      deviceId,
      registeredAt: new Date(),
      changedAt: new Date(),
      lastDeviceEventPosition: 1,
      ...values,
    }),
  );
}

const courseRows = (eventId: string) =>
  db
    .select({ name: courses.name, sortOrder: courses.sortOrder, lengthM: courses.lengthM, deleted: courses.deletedAt })
    .from(courses)
    .where(eq(courses.eventId, eventId))
    .orderBy(asc(courses.name));

it("accepts only a name and a real date for an event", () => {
  expect(parseEventInput({ name: " Neljapäevak 50 ", date: "2026-12-17" })).toEqual({
    name: "Neljapäevak 50",
    eventDate: "2026-12-17",
  });
  for (const bad of [null, {}, { name: "", date: "2026-12-17" }, { name: "x", date: "2026-02-30" }, { name: "x", date: "17.12.2026" }]) {
    expect(parseEventInput(bad)).toBeNull();
  }
});

it("saves courses in the given order and soft-deletes the ones left out", async () => {
  const event = await newEvent("Neljapäevak 50", "2026-12-17");
  const other = await newEvent("Neljapäevak 51", "2026-12-24");
  const course = (name: string, id: string | null = null) => ({ id, name, lengthM: 4200, points: null });

  const first = (await writeTx((tx) => saveCourses(tx, event.id, [course("Pikk"), course("Lühike"), course("Keskmine")])))!;
  expect(first.map((row) => row.name)).toEqual(["Pikk", "Lühike", "Keskmine"]);
  const [pikk, luhike] = first;
  const [foreign] = (await writeTx((tx) => saveCourses(tx, other.id, [course("Võõras")])))!;

  // reordered, one renamed, one left out, one new; an id of another event's course makes a new course here
  const second = (await writeTx((tx) =>
    saveCourses(tx, event.id, [course("Lühike", luhike.id), course("Väga pikk", pikk.id), course("Uus"), course("Kopeeritud", foreign.id)]),
  ))!;
  expect(second.map((row) => row.name)).toEqual(["Lühike", "Väga pikk", "Uus", "Kopeeritud"]);
  expect(second.slice(0, 2).map((row) => row.id)).toEqual([luhike.id, pikk.id]);
  expect(second[1].lengthM).toBe(4200);
  expect(second[3].id).not.toBe(foreign.id);
  expect((await courseRows(event.id)).map((row) => [row.name, row.sortOrder, row.deleted !== null])).toEqual([
    ["Keskmine", 2, true],
    ["Kopeeritud", 3, false],
    ["Lühike", 0, false],
    ["Uus", 2, false],
    ["Väga pikk", 1, false],
  ]);
  expect((await listCourses(db, other.id)).map((row) => row.name)).toEqual(["Võõras"]);

  expect(await writeTx((tx) => saveCourses(tx, randomUUID(), [course("x")]))).toBeNull();
});

it("soft-deletes an event with its courses and restores both", async () => {
  const event = await newEvent("Neljapäevak 50", "2026-12-17");
  const empty = await newEvent("Tühi", "2026-12-18");
  const saved = (await writeTx((tx) =>
    saveCourses(tx, event.id, [
      { id: null, name: "Pikk", lengthM: null, points: null },
      { id: null, name: "Varem eemaldatud", lengthM: null, points: null },
    ]),
  ))!;
  await writeTx((tx) => saveCourses(tx, event.id, [{ ...saved[0] }]));
  await register(event.id, "100");
  await register(event.id, "101", { cancelledAt: new Date() });

  expect(await writeTx((tx) => deleteEvent(tx, event.id, adminId))).toBe(true);
  expect(await writeTx((tx) => deleteEvent(tx, event.id, adminId))).toBe(false);
  await writeTx((tx) => deleteEvent(tx, empty.id, adminId));

  expect(await getEvent(db, event.id)).toBeNull();
  expect(await listCourses(db, event.id)).toEqual([]);
  // the registrations are kept, and the event is offered for restoring because it has one that counts
  expect(await db.select().from(registrations)).toHaveLength(2);
  expect(await listEvents(db)).toEqual({
    events: [],
    deletedEvents: [{ id: event.id, name: "Neljapäevak 50", eventDate: "2026-12-17", deleted: true, registrationCount: 1 }],
  });

  expect(await writeTx((tx) => restoreEvent(tx, event.id, adminId))).toBe(true);
  expect(await writeTx((tx) => restoreEvent(tx, event.id, adminId))).toBe(false);
  expect((await listEvents(db)).events).toMatchObject([{ id: event.id, deleted: false, registrationCount: 1 }]);
  // the course removed before the event was deleted stays removed
  expect((await listCourses(db, event.id)).map((row) => row.name)).toEqual(["Pikk"]);
  expect((await db.select().from(auditLog).orderBy(asc(auditLog.id))).map((row) => [row.action, row.actorId])).toEqual([
    ["event_deleted", adminId],
    ["event_deleted", adminId],
    ["event_restored", adminId],
  ]);
});

it("lists an event's registrations and totals them without the cancelled ones", async () => {
  const event = await newEvent("Neljapäevak 50", "2026-12-17");
  const other = await newEvent("Neljapäevak 51", "2026-12-24");
  const { course, group, school, club } = await writeTx(async (tx) => {
    await tx.insert(competitors).values([
      { eolCode: "100", firstName: "Mari", lastName: "Maasikas" },
      { eolCode: "101", firstName: "Jüri", lastName: "Juurikas" },
    ]);
    const [course] = await tx.insert(courses).values({ eventId: event.id, name: "Pikk" }).returning();
    const [group] = await tx.insert(competitionGroups).values({ name: "M21", priceCents: 1200 }).returning();
    // two groups with one name: told apart by id
    const [school, club] = await tx
      .insert(paymentGroups)
      .values([
        { name: "Kool", usesVouchers: true },
        { name: "Kool", usesVouchers: false },
      ])
      .returning();
    return { course, group, school, club };
  });
  const at = (minute: number) => ({ registeredAt: new Date(Date.UTC(2026, 11, 17, 15, minute)) });

  await register(event.id, "100", { ...at(1), courseId: course.id, competitionGroupId: group.id });
  await register(event.id, "101", { ...at(2), paymentMethod: "stebby", paidCents: 0 });
  // paid by a voucher group without a voucher; names a course and a competitor the portal does not have
  await register(event.id, "102", { ...at(3), paymentMethod: "other", paidCents: 0, paymentGroupId: school.id, courseId: randomUUID() });
  await register(event.id, "103", { ...at(4), paymentMethod: "other", paidCents: 0, paymentGroupId: school.id, voucherId: randomUUID() });
  await register(event.id, "104", { ...at(5), paymentMethod: "other", paidCents: 600, paymentGroupId: club.id });
  await register(event.id, "105", { ...at(6), priceCents: 5000, paidCents: 5000, cancelledAt: new Date() });
  await register(other.id, "100", { priceCents: 9900, paidCents: 9900 });

  const { registrations: rows, totals } = await eventRegistrations(db, event.id);
  expect(rows.map((row) => row.eolCode)).toEqual(["105", "104", "103", "102", "101", "100"]);
  expect(rows.at(-1)).toMatchObject({
    firstName: "Mari",
    lastName: "Maasikas",
    courseName: "Pikk",
    competitionGroupName: "M21",
    paymentMethod: "cash",
    paymentGroupId: null,
    paymentGroupName: null,
    withoutVoucher: false,
    deviceName: "Tahvel 1",
    cancelled: false,
  });
  expect(rows.map((row) => [row.eolCode, row.paymentGroupId, row.paymentGroupName, row.withoutVoucher]).slice(1, 4)).toEqual([
    ["104", club.id, "Kool", false],
    ["103", school.id, "Kool", false],
    ["102", school.id, "Kool", true],
  ]);
  expect(rows[3]).toMatchObject({ firstName: null, lastName: null, courseName: null });
  expect(rows[3].courseId).not.toBeNull();
  expect(rows[0].cancelled).toBe(true);

  expect(totals).toEqual({
    count: 5,
    priceCents: 6000,
    paidCents: 1800,
    byMethod: [
      { paymentMethod: "cash", count: 1, priceCents: 1200, paidCents: 1200 },
      { paymentMethod: "other", count: 3, priceCents: 3600, paidCents: 600 },
      { paymentMethod: "stebby", count: 1, priceCents: 1200, paidCents: 0 },
    ],
  });
});

it("counts today's registrations for the live page", async () => {
  expect(await liveCount(db, "2026-12-17")).toEqual({ count: 0, eventName: null, eventId: null, lastUploadAt: null });

  const deleted = await newEvent("Kustutatud", "2026-12-17");
  await register(deleted.id, "100");
  await writeTx((tx) => deleteEvent(tx, deleted.id, adminId));
  const today = await newEvent("Neljapäevak 50", "2026-12-17");
  const tomorrow = await newEvent("Neljapäevak 51", "2026-12-18");
  await register(today.id, "100");
  await register(today.id, "101");
  await register(today.id, "102", { cancelledAt: new Date() });
  await register(tomorrow.id, "100");
  const seen = new Date("2026-12-17T10:00:00Z");
  await db.insert(devices).values({ name: "Tahvel 2", lastSeenAt: new Date("2026-12-17T09:00:00Z") });
  await db.update(devices).set({ lastSeenAt: seen }).where(eq(devices.id, deviceId));

  expect(await liveCount(db, "2026-12-17")).toEqual({ count: 2, eventName: "Neljapäevak 50", eventId: today.id, lastUploadAt: seen });
  expect(await liveCount(db, "2026-12-19")).toMatchObject({ count: 0, eventName: null });
});

it("the live route answers 503, not a count, when the database fails", async () => {
  const ok = await liveRoute();
  expect(ok.status).toBe(200);
  expect(await ok.json()).toMatchObject({ count: 0 });

  vi.spyOn(db, "select").mockImplementation(() => {
    throw new Error("connection refused");
  });
  const failed = await liveRoute();
  expect(failed.status).toBe(503);
  expect(await failed.json()).not.toHaveProperty("count");
});

it("event routes: an id that is not a uuid is 404; delete is soft and hides the event", async () => {
  vi.mocked(auth).mockResolvedValue({ user: { id: adminId }, expires: "" } as never);
  const call = (handler: typeof getRoute, eventId: string, method = "GET") =>
    handler(new NextRequest("http://portal/api/admin/events/x", { method }), { params: Promise.resolve({ eventId }) });
  const event = await newEvent("Neljapäevak 50", "2026-12-17");
  await register(event.id, "100");

  expect((await call(getRoute, "evt_20261217_old")).status).toBe(404);
  expect((await call(deleteRoute, "evt_20261217_old", "DELETE")).status).toBe(404);
  expect(await (await call(getRoute, event.id)).json()).toMatchObject({
    event: { id: event.id, name: "Neljapäevak 50", eventDate: "2026-12-17" },
    registrations: [{ eolCode: "100" }],
    totals: { count: 1 },
  });
  expect((await call(deleteRoute, event.id, "DELETE")).status).toBe(200);
  expect((await call(getRoute, event.id)).status).toBe(404);
  expect(await db.select({ id: events.id }).from(events)).toEqual([{ id: event.id }]);
});

it("makes Excel sheet names unique and valid", () => {
  const long = "Väga pika nimega maksegrupp nr 1 ja veel";
  const names = uniqueSheetNames(["Kool", "kool", "A/B: [x]", long, long, ""], ["Competitors"]);
  expect(names).toEqual(["Kool", "kool (2)", "A B   x", "Väga pika nimega maksegrupp nr", "Väga pika nimega maksegrupp (2)", "-"]);
  expect(names.every((name) => name.length <= 31)).toBe(true);
  expect(uniqueSheetNames(["Competitors"], ["Competitors"])).toEqual(["Competitors (2)"]);
});
