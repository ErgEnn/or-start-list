import { and, asc, eq, isNull, notInArray, sql } from "drizzle-orm";
import type { Db } from "@/lib/db";
import { competitors, mapPreferences } from "@/lib/db/schema";
import { unknownEolCodes } from "@/lib/payment-groups";

// A competitor's usual course and whether they get a waterproof map. Writes take a writeTx transaction.

const live = (eolCode: string) => and(eq(mapPreferences.eolCode, eolCode), isNull(mapPreferences.deletedAt));

export function listMapPreferences(db: Db) {
  return db
    .select({
      eolCode: mapPreferences.eolCode,
      courseName: mapPreferences.courseName,
      waterproofMap: mapPreferences.waterproofMap,
      firstName: competitors.firstName,
      lastName: competitors.lastName,
      club: competitors.club,
    })
    .from(mapPreferences)
    .leftJoin(competitors, eq(competitors.eolCode, mapPreferences.eolCode))
    .where(isNull(mapPreferences.deletedAt))
    .orderBy(asc(competitors.lastName), asc(competitors.firstName), asc(mapPreferences.eolCode));
}

/** Adds the competitor's preference, or replaces it. */
export async function saveMapPreference(tx: Db, eolCode: string, courseName: string, waterproofMap: boolean) {
  await tx
    .insert(mapPreferences)
    .values({ eolCode, courseName, waterproofMap })
    .onConflictDoUpdate({ target: mapPreferences.eolCode, set: { courseName, waterproofMap, deletedAt: null } });
}

/** Changes the competitor's preference; `deletedAt` removes it. Returns false when they have none. */
export async function updateMapPreference(
  tx: Db,
  eolCode: string,
  change: { courseName?: string; waterproofMap?: boolean; deletedAt?: Date },
) {
  const updated = await tx.update(mapPreferences).set(change).where(live(eolCode)).returning({ eolCode: mapPreferences.eolCode });
  return updated.length > 0;
}

// One competitor per line: EOL code, course name, optionally 1 or true for a waterproof map. Null = not valid.
function parseCsv(text: string) {
  const rows = new Map<string, { eolCode: string; courseName: string; waterproofMap: boolean }>();
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim()) {
      continue;
    }
    const [eolCode, courseName = "", waterproof = ""] = line.split(/[,;]/).map((part) => part.trim());
    if (!eolCode || !courseName) {
      return null;
    }
    if (!rows.has(eolCode)) {
      rows.set(eolCode, { eolCode, courseName, waterproofMap: ["1", "true"].includes(waterproof.toLowerCase()) });
    }
  }
  return [...rows.values()];
}

/**
 * Makes the file the whole list. Applied as a difference: the trigger ignores an update that
 * changes nothing, so tablets are sent only the rows that changed, appeared or went away.
 */
export async function importMapPreferences(tx: Db, csv: string) {
  const rows = parseCsv(csv);
  if (!rows || rows.length === 0) {
    return { error: "invalid_csv" as const };
  }
  const eolCodes = rows.map((row) => row.eolCode);
  const notFound = await unknownEolCodes(tx, eolCodes);
  if (notFound.length > 0) {
    return { error: "unknown_eol" as const, notFound };
  }

  await tx
    .update(mapPreferences)
    .set({ deletedAt: new Date() })
    .where(and(isNull(mapPreferences.deletedAt), notInArray(mapPreferences.eolCode, eolCodes)));
  await tx
    .insert(mapPreferences)
    .values(rows)
    .onConflictDoUpdate({
      target: mapPreferences.eolCode,
      set: { courseName: sql`excluded.course_name`, waterproofMap: sql`excluded.waterproof_map`, deletedAt: null },
    });
  return { imported: rows.length };
}
