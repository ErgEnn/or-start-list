import { and, asc, count, desc, eq, isNotNull, isNull, max, notInArray, sql } from "drizzle-orm";
import type { Db } from "@/lib/db";
import {
  auditLog,
  competitionGroups,
  competitors,
  courses,
  devices,
  events,
  paymentGroups,
  registrations,
} from "@/lib/db/schema";

// Writes here change tables that tablets download: call them inside writeTx (lib/db.ts).

const eventFields = { id: events.id, name: events.name, eventDate: events.eventDate };
const liveEvent = (id: string) => and(eq(events.id, id), isNull(events.deletedAt));

const audit = (db: Db, adminId: string, action: string, payload: Record<string, unknown>) =>
  db.insert(auditLog).values({ actorType: "admin_user", actorId: adminId, action, payload });

/** `{ name, date }` from a form. Null unless the name is filled in and the date is a real YYYY-MM-DD day. */
export function parseEventInput(body: unknown) {
  const { name, date } = (body ?? {}) as { name?: unknown; date?: unknown };
  if (typeof name !== "string" || !name.trim() || typeof date !== "string" || !/^\d{4}-\d{2}-\d{2}$/.test(date)) {
    return null;
  }
  // 2026-02-30 parses to no day, or to another one
  const day = new Date(`${date}T00:00:00Z`);
  if (Number.isNaN(day.getTime()) || !day.toISOString().startsWith(date)) {
    return null;
  }
  return { name: name.trim(), eventDate: date };
}

/**
 * Events with their number of registrations that are not cancelled. `deletedEvents` are the
 * deleted ones that still have such registrations: the ones worth restoring.
 */
export async function listEvents(db: Db) {
  const rows = await db
    .select({
      ...eventFields,
      deleted: sql<boolean>`${events.deletedAt} is not null`,
      registrationCount: count(registrations.eolCode),
    })
    .from(events)
    .leftJoin(registrations, and(eq(registrations.eventId, events.id), isNull(registrations.cancelledAt)))
    .groupBy(events.id)
    .orderBy(asc(events.eventDate), asc(events.name));
  return {
    events: rows.filter((row) => !row.deleted),
    deletedEvents: rows.filter((row) => row.deleted && row.registrationCount > 0),
  };
}

/** Null when there is no such event, or it is deleted. */
export async function getEvent(db: Db, id: string) {
  const [event] = await db.select(eventFields).from(events).where(liveEvent(id));
  return event ?? null;
}

export async function createEvent(db: Db, values: { name: string; eventDate: string }) {
  const [event] = await db.insert(events).values(values).returning(eventFields);
  return event;
}

/** Null when there is no such event, or it is deleted. */
export async function updateEvent(db: Db, id: string, values: { name: string; eventDate: string }) {
  const [event] = await db.update(events).set(values).where(liveEvent(id)).returning(eventFields);
  return event ?? null;
}

/** Soft delete, with the event's courses. Its registrations stay. False when there is no such event. */
export async function deleteEvent(db: Db, id: string, adminId: string) {
  // one timestamp for the event and its courses: restoreEvent finds the courses by it
  const deletedAt = new Date();
  const [event] = await db.update(events).set({ deletedAt }).where(liveEvent(id)).returning({ name: events.name });
  if (!event) {
    return false;
  }
  await db.update(courses).set({ deletedAt }).where(and(eq(courses.eventId, id), isNull(courses.deletedAt)));
  await audit(db, adminId, "event_deleted", { eventId: id, name: event.name });
  return true;
}

/** Brings back a deleted event and the courses deleted with it. False when there is no such deleted event. */
export async function restoreEvent(db: Db, id: string, adminId: string) {
  const [event] = await db
    .select({ name: events.name, deletedAt: events.deletedAt })
    .from(events)
    .where(and(eq(events.id, id), isNotNull(events.deletedAt)));
  if (!event?.deletedAt) {
    return false;
  }
  // not the courses an admin had removed before the event was deleted
  await db
    .update(courses)
    .set({ deletedAt: null })
    .where(and(eq(courses.eventId, id), eq(courses.deletedAt, event.deletedAt)));
  await db.update(events).set({ deletedAt: null }).where(eq(events.id, id));
  await audit(db, adminId, "event_restored", { eventId: id, name: event.name });
  return true;
}

export function listCourses(db: Db, eventId: string) {
  return db
    .select({ id: courses.id, name: courses.name, lengthM: courses.lengthM, points: courses.points })
    .from(courses)
    .where(and(eq(courses.eventId, eventId), isNull(courses.deletedAt)))
    .orderBy(asc(courses.sortOrder), asc(courses.name));
}

export type CourseInput = { id: string | null; name: string; lengthM: number | null; points: number | null };

/**
 * Makes `items` the event's courses, in that order. A course that is left out is soft-deleted.
 * Null when there is no such event.
 */
export async function saveCourses(db: Db, eventId: string, items: CourseInput[]) {
  if (!(await getEvent(db, eventId))) {
    return null;
  }
  const kept: string[] = [];
  for (const [sortOrder, { id, ...values }] of items.entries()) {
    // only a course of this event; one that was removed in the meantime comes back
    const [updated] = id
      ? await db
          .update(courses)
          .set({ ...values, sortOrder, deletedAt: null })
          .where(and(eq(courses.id, id), eq(courses.eventId, eventId)))
          .returning({ id: courses.id })
      : [];
    const [saved] = updated
      ? [updated]
      : await db.insert(courses).values({ eventId, ...values, sortOrder }).returning({ id: courses.id });
    kept.push(saved.id);
  }
  await db
    .update(courses)
    .set({ deletedAt: new Date() })
    .where(
      and(
        eq(courses.eventId, eventId),
        isNull(courses.deletedAt),
        kept.length > 0 ? notInArray(courses.id, kept) : undefined,
      ),
    );
  return listCourses(db, eventId);
}

// the order of the payment buttons on the tablet (design.md 3.8)
const PAYMENT_METHODS = ["cash", "transfer", "debt", "other", "stebby"] as const;

/**
 * The event's registrations, newest first, and their totals. Cancelled registrations are listed
 * (`cancelled: true`) but never counted. What a registration names may be gone (its ids are not
 * foreign keys): the joined names are then null.
 */
export async function eventRegistrations(db: Db, eventId: string) {
  const rows = await db
    .select({
      eolCode: registrations.eolCode,
      firstName: competitors.firstName,
      lastName: competitors.lastName,
      courseId: registrations.courseId,
      courseName: courses.name,
      competitionGroupName: competitionGroups.name,
      priceCents: registrations.priceCents,
      paidCents: registrations.paidCents,
      paymentMethod: registrations.paymentMethod,
      paymentGroupId: registrations.paymentGroupId,
      paymentGroupName: paymentGroups.name,
      // paid by a group that works with vouchers, but no voucher was spent: for an admin to settle
      withoutVoucher: sql<boolean>`coalesce(${paymentGroups.usesVouchers} and ${registrations.voucherId} is null, false)`,
      deviceName: devices.name,
      registeredAt: registrations.registeredAt,
      cancelled: sql<boolean>`${registrations.cancelledAt} is not null`,
    })
    .from(registrations)
    .leftJoin(competitors, eq(competitors.eolCode, registrations.eolCode))
    .leftJoin(courses, eq(courses.id, registrations.courseId))
    .leftJoin(competitionGroups, eq(competitionGroups.id, registrations.competitionGroupId))
    .leftJoin(paymentGroups, eq(paymentGroups.id, registrations.paymentGroupId))
    .leftJoin(devices, eq(devices.id, registrations.deviceId))
    .where(eq(registrations.eventId, eventId))
    .orderBy(desc(registrations.registeredAt), asc(competitors.lastName), asc(competitors.firstName));

  const sum = () => ({ count: 0, priceCents: 0, paidCents: 0 });
  const total = sum();
  const byMethod = new Map(PAYMENT_METHODS.map((method) => [method, sum()]));
  for (const row of rows) {
    if (row.cancelled) {
      continue;
    }
    for (const into of [total, byMethod.get(row.paymentMethod)!]) {
      into.count += 1;
      into.priceCents += row.priceCents;
      into.paidCents += row.paidCents;
    }
  }
  return {
    registrations: rows,
    totals: {
      ...total,
      byMethod: PAYMENT_METHODS.map((paymentMethod) => ({ paymentMethod, ...byMethod.get(paymentMethod)! })).filter(
        (method) => method.count > 0,
      ),
    },
  };
}

/**
 * For the public counter: the registrations that are not cancelled at the event held on `today`
 * (YYYY-MM-DD), and when a tablet last reached the portal. A tablet uploads every 30 seconds even
 * when it has nothing to send (protocol.md 4), so an old time means that no tablet is connected.
 */
export async function liveCount(db: Db, today: string) {
  const [event] = await db
    .select({ eventId: events.id, eventName: events.name, count: count(registrations.eolCode) })
    .from(events)
    .leftJoin(registrations, and(eq(registrations.eventId, events.id), isNull(registrations.cancelledAt)))
    .where(and(eq(events.eventDate, today), isNull(events.deletedAt)))
    .groupBy(events.id)
    .orderBy(asc(events.createdAt), asc(events.id))
    .limit(1);
  const [{ lastUploadAt }] = await db.select({ lastUploadAt: max(devices.lastSeenAt) }).from(devices);
  return { count: event?.count ?? 0, eventName: event?.eventName ?? null, eventId: event?.eventId ?? null, lastUploadAt };
}
