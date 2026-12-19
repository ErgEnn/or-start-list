import { sql } from "drizzle-orm";
import {
  bigint,
  boolean,
  check,
  date,
  index,
  integer,
  jsonb,
  pgTable,
  primaryKey,
  text,
  timestamp,
  unique,
  uniqueIndex,
  uuid,
} from "drizzle-orm/pg-core";

// The only schema definition. After changing it run `pnpm db:generate` and commit the new file in
// drizzle/; migrations are applied at start-up (instrumentation.ts), never by hand.
//
// Tables that tablets download carry `rev` and `updated_at`. Both are filled by the bump_rev()
// trigger (drizzle/0001_sync_rev.sql) on every real change, so application code never writes them.
// Rules for those tables:
//   - write only inside writeTx() (lib/db.ts), which serialises revisions;
//   - never DELETE (a trigger refuses it): set `deleted_at`, and clear it to restore.
//     Registrations use `cancelled_at` and corrections use `status` instead;
//   - a new downloaded table needs its triggers in a hand-written migration and an entry in
//     lib/sync/changes.ts.
// Money is integer cents. Ids that arrive from a tablet (on registrations) are not foreign keys:
// a registration must never fail to store because something it names is gone.

const ts = (name: string) => timestamp(name, { withTimezone: true });

// functions, not shared objects: a shared column builder would give every table the same constraint name
const revColumns = () => ({
  updatedAt: ts("updated_at").notNull().defaultNow(),
  rev: bigint("rev", { mode: "number" }).notNull().default(0).unique(),
});
const syncColumns = () => ({ ...revColumns(), deletedAt: ts("deleted_at") });

export const adminUsers = pgTable("admin_users", {
  id: uuid("id").primaryKey().defaultRandom(),
  username: text("username").notNull().unique(),
  passwordHash: text("password_hash").notNull(),
  passwordSalt: text("password_salt").notNull(),
  displayName: text("display_name").notNull(),
  createdAt: ts("created_at").notNull().defaultNow(),
});

export const devices = pgTable(
  "devices",
  {
    id: uuid("id").primaryKey().defaultRandom(),
    name: text("name").notNull().unique(),
    status: text("status", { enum: ["pending", "active", "revoked"] }).notNull().default("pending"),
    pairingCodeHash: text("pairing_code_hash").unique(),
    pairingExpiresAt: ts("pairing_expires_at"),
    tokenHash: text("token_hash").unique(),
    pairedAt: ts("paired_at"),
    createdBy: uuid("created_by").references(() => adminUsers.id),
    createdAt: ts("created_at").notNull().defaultNow(),
    lastSeenAt: ts("last_seen_at"),
    appVersion: text("app_version"),
    platform: text("platform"),
    lastError: text("last_error"),
    pendingCount: integer("pending_count"),
  },
  (t) => [check("devices_status_check", sql`${t.status} in ('pending', 'active', 'revoked')`)],
);

export const competitors = pgTable(
  "competitors",
  {
    eolCode: text("eol_code").primaryKey(),
    firstName: text("first_name").notNull().default(""),
    lastName: text("last_name").notNull().default(""),
    // gender and birth_date are the register's values; desk changes live in competitor_corrections
    gender: text("gender", { enum: ["male", "female"] }),
    birthDate: date("birth_date"),
    club: text("club").notNull().default(""),
    siCards: text("si_cards").array().notNull().default(sql`'{}'::text[]`),
    // null = added at a desk, the register does not have this person yet
    sourceFirstSeenAt: ts("source_first_seen_at"),
    ...syncColumns(),
  },
  (t) => [
    index("competitors_name_idx").on(t.lastName, t.firstName),
    check("competitors_gender_check", sql`${t.gender} in ('male', 'female')`),
  ],
);

export const competitorCorrections = pgTable(
  "competitor_corrections",
  {
    id: uuid("id").primaryKey().defaultRandom(),
    eolCode: text("eol_code").notNull(),
    field: text("field", { enum: ["gender", "birth"] }).notNull(),
    // 'male' / 'female', or a birth value: YYYY or YYYY-MM-DD
    value: text("value").notNull(),
    sourceValueBefore: text("source_value_before"),
    status: text("status", { enum: ["open", "resolved", "dismissed"] }).notNull().default("open"),
    correctedAt: ts("corrected_at").notNull(),
    deviceId: uuid("device_id").references(() => devices.id),
    deviceEventPosition: bigint("device_event_position", { mode: "number" }),
    resolvedAt: ts("resolved_at"),
    resolvedBy: text("resolved_by"),
    ...revColumns(),
  },
  (t) => [
    unique("competitor_corrections_code_field_unique").on(t.eolCode, t.field),
    index("competitor_corrections_open_idx").on(t.eolCode).where(sql`${t.status} = 'open'`),
    check("competitor_corrections_field_check", sql`${t.field} in ('gender', 'birth')`),
    check("competitor_corrections_status_check", sql`${t.status} in ('open', 'resolved', 'dismissed')`),
  ],
);

export const events = pgTable(
  "events",
  {
    id: uuid("id").primaryKey().defaultRandom(),
    name: text("name").notNull(),
    eventDate: date("event_date").notNull(),
    createdAt: ts("created_at").notNull().defaultNow(),
    ...syncColumns(),
  },
  (t) => [index("events_date_idx").on(t.eventDate)],
);

export const courses = pgTable(
  "courses",
  {
    id: uuid("id").primaryKey().defaultRandom(),
    eventId: uuid("event_id")
      .notNull()
      .references(() => events.id),
    name: text("name").notNull(),
    lengthM: integer("length_m"),
    points: integer("points"),
    sortOrder: integer("sort_order").notNull().default(0),
    ...syncColumns(),
  },
  (t) => [index("courses_event_idx").on(t.eventId)],
);

export const competitionGroups = pgTable(
  "competition_groups",
  {
    id: uuid("id").primaryKey().defaultRandom(),
    name: text("name").notNull(),
    gender: text("gender", { enum: ["male", "female"] }),
    minBirthYear: integer("min_birth_year"),
    maxBirthYear: integer("max_birth_year"),
    priceCents: integer("price_cents").notNull(),
    ...syncColumns(),
  },
  (t) => [
    uniqueIndex("competition_groups_name_live_idx").on(t.name).where(sql`${t.deletedAt} is null`),
    check("competition_groups_gender_check", sql`${t.gender} in ('male', 'female')`),
  ],
);

export const paymentGroups = pgTable(
  "payment_groups",
  {
    id: uuid("id").primaryKey().defaultRandom(),
    name: text("name").notNull(),
    colorHex: text("color_hex"),
    priceOverrideCents: integer("price_override_cents"),
    autoFromRegistrations: boolean("auto_from_registrations").notNull().default(false),
    // true: a competitor is covered once per voucher; false: every member is covered at every event
    usesVouchers: boolean("uses_vouchers").notNull().default(false),
    sortOrder: integer("sort_order").notNull().default(0),
    ...syncColumns(),
  },
  (t) => [check("payment_groups_color_check", sql`${t.colorHex} ~ '^#[0-9A-Fa-f]{6}$'`)],
);

export const paymentGroupMembers = pgTable(
  "payment_group_members",
  {
    paymentGroupId: uuid("payment_group_id")
      .notNull()
      .references(() => paymentGroups.id),
    eolCode: text("eol_code").notNull(),
    priceOverrideCents: integer("price_override_cents"),
    ...syncColumns(),
  },
  (t) => [
    primaryKey({ columns: [t.paymentGroupId, t.eolCode] }),
    index("payment_group_members_code_idx").on(t.eolCode),
  ],
);

// Single use. Nothing stores "used": a voucher is used while a registration that is not cancelled
// names it (lib/vouchers.ts).
export const vouchers = pgTable(
  "vouchers",
  {
    id: uuid("id").primaryKey().defaultRandom(),
    paymentGroupId: uuid("payment_group_id")
      .notNull()
      .references(() => paymentGroups.id),
    eolCode: text("eol_code").notNull(),
    note: text("note"),
    createdAt: ts("created_at").notNull().defaultNow(),
    createdBy: uuid("created_by").references(() => adminUsers.id),
    ...syncColumns(),
  },
  (t) => [index("vouchers_group_code_idx").on(t.paymentGroupId, t.eolCode)],
);

export const mapPreferences = pgTable("map_preferences", {
  eolCode: text("eol_code").primaryKey(),
  courseName: text("course_name").notNull(),
  waterproofMap: boolean("waterproof_map").notNull().default(false),
  ...syncColumns(),
});

export const reservedCodes = pgTable("reserved_codes", {
  code: text("code").primaryKey(),
  claimedAt: ts("claimed_at"),
  claimedByDevice: uuid("claimed_by_device").references(() => devices.id),
  createdAt: ts("created_at").notNull().defaultNow(),
  ...syncColumns(),
});

export const infoPages = pgTable("info_pages", {
  id: uuid("id").primaryKey().defaultRandom(),
  title: text("title").notNull(),
  // a Tiptap JSON document
  doc: jsonb("doc").notNull(),
  sortOrder: integer("sort_order").notNull().default(0),
  ...syncColumns(),
});

// One row per competitor per event, written only by applying device events (lib/sync/ingest.ts).
export const registrations = pgTable(
  "registrations",
  {
    eventId: uuid("event_id").notNull(),
    eolCode: text("eol_code").notNull(),
    // null = undecided
    courseId: uuid("course_id"),
    competitionGroupId: uuid("competition_group_id").notNull(),
    priceCents: integer("price_cents").notNull(),
    paidCents: integer("paid_cents").notNull(),
    paymentMethod: text("payment_method", { enum: ["cash", "debt", "transfer", "other", "stebby"] }).notNull(),
    // the group that paid (the protocol's payingGroupId)
    paymentGroupId: uuid("payment_group_id"),
    voucherId: uuid("voucher_id"),
    deviceId: uuid("device_id")
      .notNull()
      .references(() => devices.id),
    // tablet clock, for display only
    registeredAt: ts("registered_at").notNull(),
    changedAt: ts("changed_at").notNull(),
    cancelledAt: ts("cancelled_at"),
    lastDeviceEventPosition: bigint("last_device_event_position", { mode: "number" }).notNull(),
    ...revColumns(),
  },
  (t) => [
    primaryKey({ columns: [t.eventId, t.eolCode] }),
    index("registrations_code_idx").on(t.eolCode),
    index("registrations_payment_group_idx")
      .on(t.paymentGroupId, t.eolCode)
      .where(sql`${t.paymentGroupId} is not null and ${t.cancelledAt} is null`),
    index("registrations_voucher_idx")
      .on(t.voucherId)
      .where(sql`${t.voucherId} is not null and ${t.cancelledAt} is null`),
    check(
      "registrations_payment_method_check",
      sql`${t.paymentMethod} in ('cash', 'debt', 'transfer', 'other', 'stebby')`,
    ),
  ],
);

// One lifetime of a tablet's local database (protocol.md 4.3).
export const deviceStreams = pgTable("device_streams", {
  streamId: uuid("stream_id").primaryKey(),
  // the device that first uploaded to it
  deviceId: uuid("device_id")
    .notNull()
    .references(() => devices.id),
  headSeq: bigint("head_seq", { mode: "number" }).notNull().default(0),
  createdAt: ts("created_at").notNull().defaultNow(),
});

// Every event received, as received. Append-only apart from the two apply columns.
export const deviceEvents = pgTable(
  "device_events",
  {
    // arrival order = the order events were applied in
    position: bigint("position", { mode: "number" }).primaryKey().generatedAlwaysAsIdentity(),
    streamId: uuid("stream_id")
      .notNull()
      .references(() => deviceStreams.streamId),
    seq: bigint("seq", { mode: "number" }).notNull(),
    // minted on the tablet; the same id can arrive again in another stream after a fork
    id: uuid("id").notNull(),
    deviceId: uuid("device_id")
      .notNull()
      .references(() => devices.id),
    type: text("type").notNull(),
    payload: jsonb("payload").notNull(),
    atMs: bigint("at_ms", { mode: "number" }).notNull(),
    receivedAt: ts("received_at").notNull().defaultNow(),
    applyStatus: text("apply_status", { enum: ["pending", "applied", "skipped", "failed", "duplicate"] })
      .notNull()
      .default("pending"),
    applyNote: text("apply_note"),
  },
  (t) => [
    unique("device_events_stream_seq_unique").on(t.streamId, t.seq),
    index("device_events_id_idx").on(t.id),
    check(
      "device_events_apply_status_check",
      sql`${t.applyStatus} in ('pending', 'applied', 'skipped', 'failed', 'duplicate')`,
    ),
  ],
);

// Single row. `epoch` changes when tablets must download everything again (protocol.md 5.4).
export const syncMeta = pgTable(
  "sync_meta",
  {
    id: boolean("id").primaryKey().default(true),
    epoch: uuid("epoch").notNull().defaultRandom(),
  },
  (t) => [check("sync_meta_single_row", sql`${t.id}`)],
);

export const importRuns = pgTable(
  "import_runs",
  {
    id: integer("id").primaryKey().generatedAlwaysAsIdentity(),
    source: text("source", { enum: ["xml", "csv"] }).notNull(),
    trigger: text("trigger").notNull(),
    startedAt: ts("started_at").notNull().defaultNow(),
    finishedAt: ts("finished_at"),
    status: text("status", { enum: ["ok", "unchanged", "failed"] }),
    bodySha256: text("body_sha256"),
    rowCount: integer("row_count"),
    changedCount: integer("changed_count"),
    removedCount: integer("removed_count"),
    correctionsResolved: integer("corrections_resolved"),
    error: text("error"),
  },
  (t) => [index("import_runs_source_started_idx").on(t.source, t.startedAt.desc())],
);

// Admin actions only. Never put a secret in the payload.
export const auditLog = pgTable("audit_log", {
  id: integer("id").primaryKey().generatedAlwaysAsIdentity(),
  actorType: text("actor_type").notNull(),
  actorId: text("actor_id").notNull(),
  action: text("action").notNull(),
  payload: jsonb("payload").notNull().default({}),
  createdAt: ts("created_at").notNull().defaultNow(),
});
