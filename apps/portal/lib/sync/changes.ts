import { sql, type SQL } from "drizzle-orm";
import type { AnyPgColumn, PgTable } from "drizzle-orm/pg-core";
import type { Db } from "@/lib/db";
import {
  competitionGroups,
  competitorCorrections,
  competitors,
  courses,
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
import type { ChangeRow, ChangesResponse, Lane } from "./protocol";

type Collection = {
  c: ChangeRow["c"];
  table: PgTable & { rev: AnyPgColumn };
  /** SQL for "this row no longer exists" */
  del: SQL;
  /** the row's body: wire field name -> column or expression (protocol.md 5.2) */
  body: Record<string, AnyPgColumn | SQL>;
};

const softDeleted = (table: { deletedAt: AnyPgColumn }) => sql`${table.deletedAt} is not null`;

/** Everything tablets download. A new downloaded table goes here (and gets its triggers in a migration). */
export const lanes: Record<Lane, Collection[]> = {
  core: [
    {
      c: "event",
      table: events,
      del: softDeleted(events),
      body: { id: events.id, name: events.name, date: events.eventDate },
    },
    {
      c: "course",
      table: courses,
      del: softDeleted(courses),
      body: {
        id: courses.id,
        eventId: courses.eventId,
        name: courses.name,
        lengthM: courses.lengthM,
        points: courses.points,
        sortOrder: courses.sortOrder,
      },
    },
    {
      c: "competitionGroup",
      table: competitionGroups,
      del: softDeleted(competitionGroups),
      body: {
        id: competitionGroups.id,
        name: competitionGroups.name,
        gender: competitionGroups.gender,
        minBirthYear: competitionGroups.minBirthYear,
        maxBirthYear: competitionGroups.maxBirthYear,
        priceCents: competitionGroups.priceCents,
      },
    },
    {
      c: "paymentGroup",
      table: paymentGroups,
      del: softDeleted(paymentGroups),
      body: {
        id: paymentGroups.id,
        name: paymentGroups.name,
        color: paymentGroups.colorHex,
        priceOverrideCents: paymentGroups.priceOverrideCents,
        sortOrder: paymentGroups.sortOrder,
        autoFromRegistrations: paymentGroups.autoFromRegistrations,
        usesVouchers: paymentGroups.usesVouchers,
      },
    },
    {
      c: "groupMember",
      table: paymentGroupMembers,
      del: softDeleted(paymentGroupMembers),
      body: {
        paymentGroupId: paymentGroupMembers.paymentGroupId,
        competitorId: paymentGroupMembers.eolCode,
        priceOverrideCents: paymentGroupMembers.priceOverrideCents,
      },
    },
    {
      c: "voucher",
      table: vouchers,
      del: softDeleted(vouchers),
      body: { id: vouchers.id, paymentGroupId: vouchers.paymentGroupId, competitorId: vouchers.eolCode },
    },
    {
      c: "mapPreference",
      table: mapPreferences,
      del: softDeleted(mapPreferences),
      body: {
        competitorId: mapPreferences.eolCode,
        courseName: mapPreferences.courseName,
        waterproofMap: mapPreferences.waterproofMap,
      },
    },
    {
      c: "reservedCode",
      table: reservedCodes,
      del: softDeleted(reservedCodes),
      body: { code: reservedCodes.code, claimed: sql`${reservedCodes.claimedAt} is not null` },
    },
    {
      c: "infoPage",
      table: infoPages,
      del: softDeleted(infoPages),
      body: { id: infoPages.id, title: infoPages.title, sortOrder: infoPages.sortOrder, doc: infoPages.doc },
    },
    {
      c: "correction",
      table: competitorCorrections,
      // only an open correction overrides the register
      del: sql`${competitorCorrections.status} <> 'open'`,
      body: {
        competitorId: competitorCorrections.eolCode,
        field: competitorCorrections.field,
        value: competitorCorrections.value,
      },
    },
  ],
  registrations: [
    {
      c: "registration",
      table: registrations,
      // a cancelled registration is still a row; `cancelled` says so
      del: sql`false`,
      body: {
        eventId: registrations.eventId,
        competitorId: registrations.eolCode,
        courseId: registrations.courseId,
        competitionGroupId: registrations.competitionGroupId,
        priceCents: registrations.priceCents,
        paidCents: registrations.paidCents,
        paymentMethod: registrations.paymentMethod,
        payingGroupId: registrations.paymentGroupId,
        voucherId: registrations.voucherId,
        cancelled: sql`${registrations.cancelledAt} is not null`,
        changedAtMs: sql`(extract(epoch from ${registrations.changedAt}) * 1000)::bigint`,
      },
    },
  ],
  directory: [
    {
      c: "competitor",
      table: competitors,
      del: softDeleted(competitors),
      body: {
        id: competitors.eolCode,
        firstName: competitors.firstName,
        lastName: competitors.lastName,
        gender: competitors.gender,
        birth: competitors.birthDate,
        club: competitors.club,
        siCards: competitors.siCards,
        provisional: sql`${competitors.sourceFirstSeenAt} is null`,
      },
    },
  ],
};

// keys are the constants above, never input
const jsonObject = (fields: Record<string, AnyPgColumn | SQL | string>) =>
  sql`json_build_object(${sql.join(
    Object.entries(fields).map(([key, value]) =>
      typeof value === "string" ? sql.raw(`'${key}', '${value}'`) : sql`${sql.raw(`'${key}'`)}, ${value}`,
    ),
    sql`, `,
  )})`;

// A first download (since = 0) leaves out rows that are already gone.
const newerThan = ({ table, del }: Collection, since: number) =>
  since === 0 ? sql`not (${del})` : sql`${table.rev} > ${since}`;

/**
 * One page of a lane: rows with rev > since, lowest first, across the lane's tables
 * (protocol.md 5). A single statement, so the page, its counts and the epoch come from one snapshot.
 */
export async function changesSince(db: Db, lane: Lane, since: number, limit: number): Promise<ChangesResponse> {
  const collections = lanes[lane];
  const rows = sql.join(
    collections.map((collection) => {
      const { c, table, del, body } = collection;
      const item = jsonObject({ c, rev: table.rev, del, body: jsonObject(body) });
      return sql`select ${table.rev} as rev, ${item} as item from ${table} where ${newerThan(collection, since)}`;
    }),
    sql` union all `,
  );
  const total = sql.join(
    collections.map((collection) => sql`(select count(*) from ${collection.table} where ${newerThan(collection, since)})`),
    sql` + `,
  );

  const [page] = await db
    .select({
      epoch: syncMeta.epoch,
      newestRev: sql`(select case when is_called then last_value else 0 end from sync_rev)`.mapWith(Number),
      total: sql`(${total})`.mapWith(Number),
      rows: sql<ChangeRow[]>`(
        select coalesce(json_agg(page.item order by page.rev), '[]'::json)
        from (select * from (${rows}) lane order by rev limit ${limit}) page
      )`,
    })
    .from(syncMeta);

  // A cursor from a future this database never had: it was restored from a backup, so tablets
  // hold rows it no longer has. A new epoch makes them download everything again (protocol.md 5.4).
  const epoch = since > page.newestRev ? await rotateEpoch(db) : page.epoch;
  const remaining = page.total - page.rows.length;
  return { epoch, next: page.rows.at(-1)?.rev ?? since, more: remaining > 0, remaining, rows: page.rows };
}

export async function rotateEpoch(db: Db): Promise<string> {
  const [row] = await db
    .update(syncMeta)
    .set({ epoch: sql`gen_random_uuid()` })
    .returning({ epoch: syncMeta.epoch });
  return row.epoch;
}

/** The epoch and each lane's newest revision, for the upload response. */
export async function syncHeads(db: Db) {
  const head = (lane: Lane) =>
    sql`greatest(${sql.join(
      lanes[lane].map(({ table }) => sql`(select coalesce(max(${table.rev}), 0) from ${table})`),
      sql`, `,
    )})`.mapWith(Number);
  const [row] = await db
    .select({ epoch: syncMeta.epoch, core: head("core"), registrations: head("registrations"), directory: head("directory") })
    .from(syncMeta);
  return { epoch: row.epoch, heads: { core: row.core, registrations: row.registrations, directory: row.directory } };
}
