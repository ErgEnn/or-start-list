import { and, asc, eq, isNull, ne } from "drizzle-orm";
import { z } from "zod";
import type { Db } from "@/lib/db";
import { competitionGroups } from "@/lib/db/schema";

// Writes here change a table that tablets download: call them inside writeTx (lib/db.ts). Its lock
// also makes "is the name free?" followed by the write safe.

const optional = <T extends z.ZodTypeAny>(schema: T) => schema.nullish().transform((value) => value ?? null);

/** A group as the admin API receives it. */
export const competitionGroupSchema = z
  .object({
    name: z.string().trim().min(1).max(100),
    gender: optional(z.enum(["male", "female"])),
    minBirthYear: optional(z.number().int()),
    maxBirthYear: optional(z.number().int()),
    priceCents: z.number().int().min(0),
  })
  .refine((group) => group.minBirthYear === null || group.maxBirthYear === null || group.minBirthYear <= group.maxBirthYear);

export type CompetitionGroupInput = z.infer<typeof competitionGroupSchema>;

const live = (id: string) => and(eq(competitionGroups.id, id), isNull(competitionGroups.deletedAt));

// a deleted group does not hold its name
async function nameTaken(db: Db, name: string, exceptId?: string) {
  const rows = await db
    .select({ id: competitionGroups.id })
    .from(competitionGroups)
    .where(
      and(
        eq(competitionGroups.name, name),
        isNull(competitionGroups.deletedAt),
        exceptId ? ne(competitionGroups.id, exceptId) : undefined,
      ),
    )
    .limit(1);
  return rows.length > 0;
}

export function listCompetitionGroups(db: Db) {
  return db
    .select({
      id: competitionGroups.id,
      name: competitionGroups.name,
      gender: competitionGroups.gender,
      minBirthYear: competitionGroups.minBirthYear,
      maxBirthYear: competitionGroups.maxBirthYear,
      priceCents: competitionGroups.priceCents,
    })
    .from(competitionGroups)
    .where(isNull(competitionGroups.deletedAt))
    .orderBy(asc(competitionGroups.name));
}

/** Returns null when the name is taken. */
export async function createCompetitionGroup(db: Db, values: CompetitionGroupInput) {
  if (await nameTaken(db, values.name)) {
    return null;
  }
  const [group] = await db.insert(competitionGroups).values(values).returning({ id: competitionGroups.id });
  return group;
}

export async function updateCompetitionGroup(db: Db, id: string, values: CompetitionGroupInput) {
  if (await nameTaken(db, values.name, id)) {
    return "conflict" as const;
  }
  const updated = await db.update(competitionGroups).set(values).where(live(id)).returning({ id: competitionGroups.id });
  return updated.length > 0 ? ("ok" as const) : ("not_found" as const);
}

/** Soft delete: registrations that name the group keep showing its name. False when there is no such group. */
export async function deleteCompetitionGroup(db: Db, id: string) {
  const deleted = await db
    .update(competitionGroups)
    .set({ deletedAt: new Date() })
    .where(live(id))
    .returning({ id: competitionGroups.id });
  return deleted.length > 0;
}
