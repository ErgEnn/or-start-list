import { and, asc, desc, eq, isNotNull, isNull, ne, or, sql } from "drizzle-orm";
import { alias } from "drizzle-orm/pg-core";
import type { Db } from "@/lib/db";
import { adminUsers, auditLog, competitorCorrections, competitors, devices } from "@/lib/db/schema";

// Desk corrections: what staff changed at a desk that the register does not say (yet).
// `competitors` always holds the register's values; an open correction overrides them.

/** The open correction of one field, to join onto `competitors`. */
export function openCorrection(field: "gender" | "birth") {
  const correction = alias(competitorCorrections, `open_${field}`);
  const on = and(eq(correction.eolCode, competitors.eolCode), eq(correction.field, field), eq(correction.status, "open"));
  return { correction, on };
}

/**
 * Closes the open corrections the register now agrees with; a year alone agrees with any date in
 * that year. Runs inside the import's write transaction. Returns how many it closed.
 */
export async function resolveAgreedCorrections(tx: Db): Promise<number> {
  const resolved = await tx
    .update(competitorCorrections)
    .set({ status: "resolved", resolvedAt: new Date(), resolvedBy: "import" })
    .from(competitors)
    .where(
      and(
        eq(competitorCorrections.status, "open"),
        eq(competitors.eolCode, competitorCorrections.eolCode),
        or(
          and(eq(competitorCorrections.field, "gender"), sql`${competitors.gender} = ${competitorCorrections.value}`),
          and(
            eq(competitorCorrections.field, "birth"),
            sql`starts_with(${competitors.birthDate}::text, ${competitorCorrections.value})`,
          ),
        ),
      ),
    )
    .returning({ id: competitorCorrections.id });
  return resolved.length;
}

// shortcut: the newest 500 and no paging; page it when somebody needs to look further back
const HISTORY_LIMIT = 500;

/** "open": corrections of people the register has. "history": resolved and dismissed ones, newest first. */
export function listCorrections(db: Db, tab: "open" | "history") {
  const registerValue = sql<string | null>`case ${competitorCorrections.field} when 'gender' then ${competitors.gender} else ${competitors.birthDate}::text end`;
  const rows = db
    .select({
      id: competitorCorrections.id,
      eolCode: competitorCorrections.eolCode,
      firstName: competitors.firstName,
      lastName: competitors.lastName,
      field: competitorCorrections.field,
      value: competitorCorrections.value,
      registerValue,
      // the register moved after the desk corrected it, and still does not agree
      registerChanged: sql<boolean>`${registerValue} is distinct from ${competitorCorrections.sourceValueBefore}`,
      status: competitorCorrections.status,
      correctedAt: competitorCorrections.correctedAt,
      deviceName: devices.name,
      resolvedAt: competitorCorrections.resolvedAt,
      // "register", "import", or the admin who dismissed it
      resolvedBy: sql<string | null>`coalesce(${adminUsers.displayName}, ${competitorCorrections.resolvedBy})`,
    })
    .from(competitorCorrections)
    .innerJoin(competitors, eq(competitors.eolCode, competitorCorrections.eolCode))
    .leftJoin(devices, eq(devices.id, competitorCorrections.deviceId))
    .leftJoin(adminUsers, sql`${adminUsers.id}::text = ${competitorCorrections.resolvedBy}`);
  return tab === "open"
    ? rows
        .where(
          and(eq(competitorCorrections.status, "open"), isNotNull(competitors.sourceFirstSeenAt), isNull(competitors.deletedAt)),
        )
        .orderBy(asc(competitors.lastName), asc(competitors.firstName), asc(competitorCorrections.field))
    : rows
        .where(ne(competitorCorrections.status, "open"))
        .orderBy(desc(competitorCorrections.resolvedAt))
        .limit(HISTORY_LIMIT);
}

/** People added at a desk whom the register does not have (yet), with what the desk entered. */
export function listDeskAdded(db: Db) {
  const gender = openCorrection("gender");
  const birth = openCorrection("birth");
  return db
    .select({
      eolCode: competitors.eolCode,
      gender: gender.correction.value,
      birth: birth.correction.value,
      // ids on registrations are not foreign keys: the event may be unknown
      firstEvent: sql<string | null>`(
        select e.name from registrations r left join events e on e.id = r.event_id
        where r.eol_code = ${competitors.eolCode} order by r.registered_at limit 1
      )`,
      reserved: sql<boolean>`exists (select 1 from reserved_codes where code = ${competitors.eolCode})`,
    })
    .from(competitors)
    .leftJoin(gender.correction, gender.on)
    .leftJoin(birth.correction, birth.on)
    .where(and(isNull(competitors.sourceFirstSeenAt), isNull(competitors.deletedAt)))
    .orderBy(asc(competitors.eolCode));
}

/** The desk was wrong: the register's value counts again. False when there is no such open correction. */
export async function dismissCorrection(tx: Db, id: string, adminId: string): Promise<boolean> {
  const [dismissed] = await tx
    .update(competitorCorrections)
    .set({ status: "dismissed", resolvedAt: new Date(), resolvedBy: adminId })
    .where(and(eq(competitorCorrections.id, id), eq(competitorCorrections.status, "open")))
    .returning({ eolCode: competitorCorrections.eolCode, field: competitorCorrections.field, value: competitorCorrections.value });
  if (!dismissed) {
    return false;
  }
  await tx
    .insert(auditLog)
    .values({ actorType: "admin_user", actorId: adminId, action: "correction_dismissed", payload: { correctionId: id, ...dismissed } });
  return true;
}
