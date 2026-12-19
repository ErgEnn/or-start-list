import { sql } from "drizzle-orm";
import type { PgDatabase, PgQueryResultHKT } from "drizzle-orm/pg-core";
import { connection } from "./db/connection";

/** The database, or a transaction on it. Data functions take one as their first argument. */
export type Db = PgDatabase<PgQueryResultHKT>;

export const db: Db = connection;

/**
 * The transaction for every change to a table that tablets download (the tables with a `rev`
 * column). It takes the portal-wide lock before touching any row and holds it until commit, so a
 * tablet that has read revision N has read every lower one (protocol.md 5.1). The lock is the one
 * bump_rev() takes; taking it only there, after a row lock, could deadlock two writers.
 */
export function writeTx<T>(fn: (tx: Db) => Promise<T>): Promise<T> {
  return db.transaction(async (tx) => {
    await tx.execute(sql`select pg_advisory_xact_lock(4711)`);
    return fn(tx);
  });
}

const UUID = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;

/** Check a route parameter before comparing it with a uuid column; PostgreSQL throws on anything else. */
export function isUuid(value: string): boolean {
  return UUID.test(value);
}
