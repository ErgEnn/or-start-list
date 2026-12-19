import { and, eq, inArray, isNotNull, isNull } from "drizzle-orm";
import { ZodError } from "zod";
import type { Db } from "@/lib/db";
import {
  competitorCorrections,
  competitors,
  deviceEvents,
  deviceStreams,
  paymentGroupMembers,
  paymentGroups,
  registrations,
  reservedCodes,
} from "@/lib/db/schema";
import { rotateEpoch } from "./changes";
import { eventPayloadSchemas, type DeviceEvent, type EventPayload, type EventType } from "./protocol";

/** The tablet's history differs from what is stored. The caller lets the transaction roll back and answers 409. */
export class StreamForkedError extends Error {}

type Applied = { status: "applied" | "skipped"; note?: string };
type Context = {
  tx: Db;
  deviceId: string;
  /** the event's row in device_events */
  position: number;
  /** tablet clock: stored for display, never compared */
  at: Date;
};

/**
 * Stores and applies one upload (protocol.md 4.3 and 4.4) and returns the stream's head, which is
 * the acknowledgement. Call it inside writeTx when there are events.
 */
export async function ingestEvents(tx: Db, deviceId: string, streamId: string, events: DeviceEvent[]): Promise<number> {
  if (events.length === 0) {
    const [stream] = await tx
      .select({ headSeq: deviceStreams.headSeq })
      .from(deviceStreams)
      .where(eq(deviceStreams.streamId, streamId));
    return stream?.headSeq ?? 0;
  }

  await tx.insert(deviceStreams).values({ streamId, deviceId }).onConflictDoNothing();
  const [stream] = await tx
    .select({ headSeq: deviceStreams.headSeq })
    .from(deviceStreams)
    .where(eq(deviceStreams.streamId, streamId))
    .for("update");
  let head = stream.headSeq;

  // what this stream already holds at the positions the request repeats
  const stored = new Map(
    (
      await tx
        .select({ seq: deviceEvents.seq, id: deviceEvents.id })
        .from(deviceEvents)
        .where(
          and(
            eq(deviceEvents.streamId, streamId),
            inArray(
              deviceEvents.seq,
              events.map((event) => event.seq),
            ),
          ),
        )
    ).map((row) => [row.seq, row.id]),
  );
  // ids received before in any stream: a tablet uploads its whole log again after a fork
  const known = new Set(
    (
      await tx
        .select({ id: deviceEvents.id })
        .from(deviceEvents)
        .where(
          inArray(
            deviceEvents.id,
            events.map((event) => event.id),
          ),
        )
    ).map((row) => row.id),
  );

  for (const [index, event] of events.entries()) {
    if (event.seq <= head) {
      if (stored.get(event.seq) !== event.id) {
        throw new StreamForkedError();
      }
      continue;
    }
    if (event.seq > head + 1) {
      // A gap at the very start: the tablet holds an acknowledgement this database does not
      // remember giving, so it was restored from a backup and tablets must download again.
      if (index === 0) {
        await rotateEpoch(tx);
      }
      break;
    }

    const duplicate = known.has(event.id);
    const [{ position }] = await tx
      .insert(deviceEvents)
      .values({
        streamId,
        seq: event.seq,
        id: event.id,
        deviceId,
        type: event.type,
        payload: event.payload,
        atMs: event.atMs,
        applyStatus: duplicate ? "duplicate" : "pending",
      })
      .returning({ position: deviceEvents.position });
    head = event.seq;
    stored.set(event.seq, event.id);
    known.add(event.id);

    if (!duplicate) {
      const result = await applyEvent({ tx, deviceId, position, at: new Date(event.atMs) }, event);
      await tx
        .update(deviceEvents)
        .set({ applyStatus: result.status, applyNote: result.note?.slice(0, 1000) ?? null })
        .where(eq(deviceEvents.position, position));
    }
  }

  await tx.update(deviceStreams).set({ headSeq: head }).where(eq(deviceStreams.streamId, streamId));
  return head;
}

// Applies one event inside a savepoint. Whatever goes wrong, the event stays stored and
// acknowledged and is flagged for an admin; it never blocks the events after it.
async function applyEvent(context: Context, event: DeviceEvent): Promise<Applied | { status: "failed"; note: string }> {
  try {
    if (!Object.hasOwn(handlers, event.type)) {
      throw new Error(`Unknown event type "${event.type}"`);
    }
    const type = event.type as EventType;
    const payload = eventPayloadSchemas[type].parse(event.payload);
    return await context.tx.transaction((savepoint) => handlers[type]({ ...context, tx: savepoint }, payload as never));
  } catch (error) {
    return { status: "failed", note: describe(error) };
  }
}

function describe(error: unknown): string {
  if (error instanceof ZodError) {
    return error.issues.map((issue) => `${issue.path.join(".")}: ${issue.message}`).join("; ");
  }
  if (error instanceof Error) {
    // Drizzle wraps the database's error; its own message is the whole query
    return error.cause instanceof Error ? error.cause.message : error.message;
  }
  return String(error);
}

const handlers: { [T in EventType]: (context: Context, payload: EventPayload<T>) => Promise<Applied> } = {
  // Everything is stored as sent. An event, course, group or voucher that is unknown, deleted or
  // (for a voucher) already named by another registration is for an admin to see, not a reason to fail.
  async "registration.saved"({ tx, deviceId, position, at }, payload) {
    await tx.insert(competitors).values({ eolCode: payload.competitorId }).onConflictDoNothing();
    const state = {
      courseId: payload.courseId,
      competitionGroupId: payload.competitionGroupId,
      priceCents: payload.priceCents,
      paidCents: payload.paidCents,
      paymentMethod: payload.paymentMethod,
      paymentGroupId: payload.payingGroupId,
      voucherId: payload.voucherId,
      deviceId,
      changedAt: at,
      cancelledAt: null,
      lastDeviceEventPosition: position,
    };
    await tx
      .insert(registrations)
      .values({ eventId: payload.eventId, eolCode: payload.competitorId, registeredAt: at, ...state })
      .onConflictDoUpdate({ target: [registrations.eventId, registrations.eolCode], set: state });
    return { status: "applied" };
  },

  async "registration.cancelled"({ tx, deviceId, position, at }, payload) {
    const cancelled = await tx
      .update(registrations)
      .set({ cancelledAt: at, changedAt: at, deviceId, lastDeviceEventPosition: position })
      .where(and(eq(registrations.eventId, payload.eventId), eq(registrations.eolCode, payload.competitorId)))
      .returning({ eolCode: registrations.eolCode });
    return cancelled.length > 0 ? { status: "applied" } : { status: "skipped", note: "No such registration" };
  },

  async "competitor.added"(context, payload) {
    const { tx, deviceId, at } = context;
    const eolCode = payload.competitorId;
    const [existing] = await tx
      .select({ gender: competitors.gender, birthDate: competitors.birthDate, deletedAt: competitors.deletedAt })
      .from(competitors)
      .where(eq(competitors.eolCode, eolCode));
    if (!existing) {
      await tx.insert(competitors).values({ eolCode });
    } else if (existing.deletedAt) {
      // The register dropped this person, yet here they are: back in the directory, as desk-added.
      await tx.update(competitors).set({ deletedAt: null, sourceFirstSeenAt: null }).where(eq(competitors.eolCode, eolCode));
    }

    // The register's values are never touched. Where the desk disagrees, a correction says so.
    if (payload.gender && payload.gender !== existing?.gender) {
      await putCorrection(context, eolCode, "gender", payload.gender, existing?.gender ?? null, "open");
    }
    const birthYear = payload.birthYear?.toString();
    if (birthYear && birthYear !== existing?.birthDate?.slice(0, 4)) {
      await putCorrection(context, eolCode, "birth", birthYear, existing?.birthDate ?? null, "open");
    }

    const claimed = await tx
      .update(reservedCodes)
      .set({ claimedAt: at, claimedByDevice: deviceId })
      .where(and(eq(reservedCodes.code, eolCode), isNull(reservedCodes.claimedAt)))
      .returning({ code: reservedCodes.code });
    return payload.reserved && claimed.length === 0
      ? { status: "applied", note: "The reserved code was already claimed or is not on the list" }
      : { status: "applied" };
  },

  async "competitor.corrected"(context, payload) {
    const eolCode = payload.competitorId;
    await context.tx.insert(competitors).values({ eolCode }).onConflictDoNothing();
    const [official] = await context.tx
      .select({ gender: competitors.gender, birthDate: competitors.birthDate })
      .from(competitors)
      .where(eq(competitors.eolCode, eolCode));
    if (payload.gender) {
      const agrees = payload.gender === official.gender;
      await putCorrection(context, eolCode, "gender", payload.gender, official.gender, agrees ? "resolved" : "open");
    }
    if (payload.birth) {
      // a year-only correction agrees with any date in that year
      const agrees = official.birthDate?.startsWith(payload.birth) ?? false;
      await putCorrection(context, eolCode, "birth", payload.birth, official.birthDate, agrees ? "resolved" : "open");
    }
    return { status: "applied" };
  },

  async "group.memberAdded"({ tx }, payload) {
    const [group] = await tx
      .select({
        deletedAt: paymentGroups.deletedAt,
        autoFromRegistrations: paymentGroups.autoFromRegistrations,
        usesVouchers: paymentGroups.usesVouchers,
      })
      .from(paymentGroups)
      .where(eq(paymentGroups.id, payload.paymentGroupId));
    if (!group || group.deletedAt) {
      return { status: "skipped", note: "The payment group is unknown or deleted" };
    }
    if (group.autoFromRegistrations || group.usesVouchers) {
      return { status: "skipped", note: "The payment group does not take members from the desk" };
    }
    await tx
      .insert(paymentGroupMembers)
      .values({ paymentGroupId: payload.paymentGroupId, eolCode: payload.competitorId })
      .onConflictDoUpdate({
        target: [paymentGroupMembers.paymentGroupId, paymentGroupMembers.eolCode],
        // a removed member comes back as the desk added them: without a price of their own
        set: { deletedAt: null, priceOverrideCents: null },
        // a current member is left alone
        setWhere: isNotNull(paymentGroupMembers.deletedAt),
      });
    return { status: "applied" };
  },
};

// One correction per competitor and field: a newer one replaces the value and reopens it.
async function putCorrection(
  { tx, deviceId, position, at }: Context,
  eolCode: string,
  field: "gender" | "birth",
  value: string,
  official: string | null,
  status: "open" | "resolved",
) {
  const correction = {
    value,
    sourceValueBefore: official,
    status,
    correctedAt: at,
    deviceId,
    deviceEventPosition: position,
    resolvedAt: status === "resolved" ? new Date() : null,
    resolvedBy: status === "resolved" ? "register" : null,
  };
  await tx
    .insert(competitorCorrections)
    .values({ eolCode, field, ...correction })
    .onConflictDoUpdate({ target: [competitorCorrections.eolCode, competitorCorrections.field], set: correction });
}
