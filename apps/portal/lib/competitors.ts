import { and, asc, count, isNull, or, sql } from "drizzle-orm";
import { openCorrection } from "@/lib/corrections";
import type { Db } from "@/lib/db";
import { competitors } from "@/lib/db/schema";

/**
 * One page of the directory, by name. Every word of `q` must be the start of the EOL code, first
 * name, last name or club. Gender and birth date are the register's; an open desk correction, the
 * value that counts, comes beside them.
 */
export async function searchCompetitors(db: Db, { q, limit, offset }: { q: string; limit: number; offset: number }) {
  // shortcut: no index, every search reads the whole directory (about 50,000 rows); add one on the lower-cased columns if it gets slow
  const searched = [competitors.eolCode, competitors.firstName, competitors.lastName, competitors.club];
  const where = and(
    isNull(competitors.deletedAt),
    ...q
      .split(/\s+/)
      .filter(Boolean)
      .map((word) => or(...searched.map((column) => sql`starts_with(lower(${column}), lower(${word}))`))),
  );
  const gender = openCorrection("gender");
  const birth = openCorrection("birth");
  const rows = await db
    .select({
      eolCode: competitors.eolCode,
      firstName: competitors.firstName,
      lastName: competitors.lastName,
      gender: competitors.gender,
      birthDate: competitors.birthDate,
      club: competitors.club,
      siCards: competitors.siCards,
      // added at a desk, the register does not have them yet
      provisional: sql<boolean>`${competitors.sourceFirstSeenAt} is null`,
      correctedGender: gender.correction.value,
      correctedBirth: birth.correction.value,
    })
    .from(competitors)
    .leftJoin(gender.correction, gender.on)
    .leftJoin(birth.correction, birth.on)
    .where(where)
    .orderBy(asc(competitors.lastName), asc(competitors.firstName), asc(competitors.eolCode))
    .limit(limit)
    .offset(offset);
  const [{ total }] = await db.select({ total: count() }).from(competitors).where(where);
  return { competitors: rows, total };
}

export type CompetitorSearchResult = Awaited<ReturnType<typeof searchCompetitors>>;
