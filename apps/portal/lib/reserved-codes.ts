import { and, asc, eq, isNotNull, isNull } from "drizzle-orm";
import type { Db } from "@/lib/db";
import { competitors, devices, reservedCodes } from "@/lib/db/schema";

// EOL codes set aside for people a desk adds. A tablet claims one (lib/sync/ingest.ts); the
// competitor it was given to is the directory row with that code. Writes take a writeTx transaction.

export function listReservedCodes(db: Db) {
  return db
    .select({
      code: reservedCodes.code,
      claimedAt: reservedCodes.claimedAt,
      deviceName: devices.name,
      firstName: competitors.firstName,
      lastName: competitors.lastName,
    })
    .from(reservedCodes)
    .leftJoin(devices, eq(devices.id, reservedCodes.claimedByDevice))
    .leftJoin(competitors, eq(competitors.eolCode, reservedCodes.code))
    .where(isNull(reservedCodes.deletedAt))
    .orderBy(asc(reservedCodes.code));
}

/** Adds the codes, bringing removed ones back, and returns those that were not already on the list. */
export async function addReservedCodes(tx: Db, codes: string[]) {
  const added = await tx
    .insert(reservedCodes)
    .values([...new Set(codes)].map((code) => ({ code })))
    .onConflictDoUpdate({
      target: reservedCodes.code,
      set: { deletedAt: null },
      setWhere: isNotNull(reservedCodes.deletedAt),
    })
    .returning({ code: reservedCodes.code });
  return added.map((row) => row.code);
}

/** Returns false when the code is not on the list. */
export async function removeReservedCode(tx: Db, code: string) {
  const removed = await tx
    .update(reservedCodes)
    .set({ deletedAt: new Date() })
    .where(and(eq(reservedCodes.code, code), isNull(reservedCodes.deletedAt)))
    .returning({ code: reservedCodes.code });
  return removed.length > 0;
}
