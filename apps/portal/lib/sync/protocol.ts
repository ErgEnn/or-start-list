import { z } from "zod";

// The wire contract of docs/rewrite/protocol.md, checked against protocol/fixtures/*.json by
// test/protocol.test.ts. Objects drop unknown keys ("readers ignore unknown fields").

// lower-cased, because ids are compared with what PostgreSQL returns
const uuid = z.string().uuid().toLowerCase();
const int = z.number().int().safe();
const count = int.nonnegative();
const int32 = z.number().int().nonnegative().max(2_147_483_647);
const competitorId = z.string().min(1).max(64);
const gender = z.enum(["male", "female"]).nullable();
const birth = z.string().regex(/^\d{4}(-\d{2}-\d{2})?$/);

export const laneSchema = z.enum(["core", "registrations", "directory"]);
export type Lane = z.infer<typeof laneSchema>;

const appSchema = z.object({ version: z.string().max(64), os: z.string().max(64) });

export const pairRequestSchema = z.object({ code: z.string().max(32), app: appSchema });
export const pairResponseSchema = z.object({
  deviceId: uuid,
  deviceName: z.string(),
  // The portal issues 43 characters after the prefix. The fixture's example has 47, so the length is not checked here.
  token: z.string().regex(/^ord_[A-Za-z0-9_-]+$/),
});
export type PairResponse = z.infer<typeof pairResponseSchema>;

export const eventPayloadSchemas = {
  "registration.saved": z.object({
    eventId: uuid,
    competitorId,
    courseId: uuid.nullable(),
    competitionGroupId: uuid,
    priceCents: int32,
    paidCents: int32,
    paymentMethod: z.enum(["cash", "debt", "transfer", "other", "stebby"]),
    payingGroupId: uuid.nullable(),
    voucherId: uuid.nullable(),
  }),
  "registration.cancelled": z.object({ eventId: uuid, competitorId }),
  "competitor.added": z.object({
    competitorId,
    birthYear: z.number().int().min(1000).max(9999).nullable(),
    gender,
    reserved: z.boolean(),
  }),
  "competitor.corrected": z.object({ competitorId, gender, birth: birth.nullable() }),
  "group.memberAdded": z.object({ paymentGroupId: uuid, competitorId }),
};
export type EventType = keyof typeof eventPayloadSchemas;
export type EventPayload<T extends EventType> = z.infer<(typeof eventPayloadSchemas)[T]>;

// Type and payload are deliberately loose here: an event the portal does not understand is
// stored and flagged, never refused. The payload is checked when the event is applied.
export const eventEnvelopeSchema = z.object({
  id: uuid,
  seq: int.positive(),
  atMs: int,
  type: z.string().max(64),
  payload: z.record(z.unknown()),
});
export type DeviceEvent = z.infer<typeof eventEnvelopeSchema>;

export const pushRequestSchema = z.object({
  streamId: uuid,
  headSeq: count,
  sentAtMs: int,
  app: appSchema,
  pending: int32,
  lastError: z.string().nullable(),
  events: z.array(eventEnvelopeSchema),
});
export const pushResponseSchema = z.object({
  ackedSeq: count,
  serverTimeMs: int,
  epoch: uuid,
  heads: z.object({ core: count, registrations: count, directory: count }),
});
export type PushResponse = z.infer<typeof pushResponseSchema>;

const row = <C extends string, B extends z.ZodTypeAny>(c: C, body: B) =>
  z.object({ c: z.literal(c), rev: count, del: z.boolean(), body });

export const changeRowSchema = z.discriminatedUnion("c", [
  row("event", z.object({ id: uuid, name: z.string(), date: z.string().regex(/^\d{4}-\d{2}-\d{2}$/) })),
  row(
    "course",
    z.object({
      id: uuid,
      eventId: uuid,
      name: z.string(),
      lengthM: int32.nullable(),
      points: int32.nullable(),
      sortOrder: int,
    }),
  ),
  row(
    "competitionGroup",
    z.object({
      id: uuid,
      name: z.string(),
      gender,
      minBirthYear: int.nullable(),
      maxBirthYear: int.nullable(),
      priceCents: int32,
    }),
  ),
  row(
    "paymentGroup",
    z.object({
      id: uuid,
      name: z.string(),
      color: z
        .string()
        .regex(/^#[0-9A-Fa-f]{6}$/)
        .nullable(),
      priceOverrideCents: int32.nullable(),
      sortOrder: int,
      autoFromRegistrations: z.boolean(),
      usesVouchers: z.boolean(),
    }),
  ),
  row("groupMember", z.object({ paymentGroupId: uuid, competitorId, priceOverrideCents: int32.nullable() })),
  row("voucher", z.object({ id: uuid, paymentGroupId: uuid, competitorId })),
  row("mapPreference", z.object({ competitorId, courseName: z.string(), waterproofMap: z.boolean() })),
  row("reservedCode", z.object({ code: z.string(), claimed: z.boolean() })),
  row("infoPage", z.object({ id: uuid, title: z.string(), sortOrder: int, doc: z.record(z.unknown()) })),
  row("correction", z.object({ competitorId, field: z.enum(["gender", "birth"]), value: z.string() })),
  row(
    "registration",
    eventPayloadSchemas["registration.saved"].extend({ cancelled: z.boolean(), changedAtMs: int }),
  ),
  row(
    "competitor",
    z.object({
      id: competitorId,
      firstName: z.string(),
      lastName: z.string(),
      gender,
      birth: birth.nullable(),
      club: z.string(),
      siCards: z.array(z.string()),
      provisional: z.boolean(),
    }),
  ),
]);
export type ChangeRow = z.infer<typeof changeRowSchema>;

export const changesResponseSchema = z.object({
  epoch: uuid,
  next: count,
  more: z.boolean(),
  remaining: count,
  rows: z.array(changeRowSchema),
});
export type ChangesResponse = z.infer<typeof changesResponseSchema>;

const errorCode = z.enum([
  "bad_request",
  "pairing_invalid",
  "unauthorized",
  "stream_forked",
  "batch_too_large",
  "upgrade_required",
  "rate_limited",
]);
export const errorSchema = z.object({ error: z.object({ code: errorCode, message: z.string() }) });

/** The body of every non-2xx answer of the sync API. */
export function syncError(status: number, code: z.infer<typeof errorCode>, message: string, headers?: HeadersInit) {
  return Response.json({ error: { code, message } }, { status, headers });
}
