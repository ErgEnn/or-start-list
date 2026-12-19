import { fileURLToPath } from "node:url";
import { getTableName, sql, type SQL } from "drizzle-orm";
import type { Db } from "@/lib/db";
import * as schema from "@/lib/db/schema";

// The database the tests run on, with the real migrations applied: PGlite in memory, or the
// PostgreSQL at TEST_DATABASE_URL. That one is wiped: point it at a throwaway database.

const migrationsFolder = fileURLToPath(new URL("../drizzle", import.meta.url));

async function connect(): Promise<{ db: Db; migrate: () => Promise<void>; close: () => Promise<void> }> {
  const url = process.env.TEST_DATABASE_URL;
  if (url) {
    const { default: pg } = await import("pg");
    const { drizzle } = await import("drizzle-orm/node-postgres");
    const { migrate } = await import("drizzle-orm/node-postgres/migrator");
    const pool = new pg.Pool({ connectionString: url });
    const db = drizzle(pool);
    await db.execute(sql`drop schema if exists drizzle cascade`);
    await db.execute(sql`drop schema public cascade`);
    await db.execute(sql`create schema public`);
    return { db, migrate: () => migrate(db, { migrationsFolder }), close: () => pool.end() };
  }
  const { PGlite } = await import("@electric-sql/pglite");
  const { drizzle } = await import("drizzle-orm/pglite");
  const { migrate } = await import("drizzle-orm/pglite/migrator");
  const client = new PGlite();
  const db = drizzle(client);
  return { db, migrate: () => migrate(db, { migrationsFolder }), close: () => client.close() };
}

const connected = await connect();
await connected.migrate();

export const testDb = connected.db;
export const migrateTestDb = connected.migrate;
export const closeTestDb = connected.close;

/** Raw SQL, for what the tests check behind the application's back. */
export async function query<T>(statement: SQL): Promise<T[]> {
  return ((await testDb.execute(statement)) as unknown as { rows: T[] }).rows;
}

const tables = Object.values(schema)
  .filter((table) => table !== schema.syncMeta)
  .map((table) => `"${getTableName(table)}"`);

/** Empties every table except sync_meta (the epoch). Revisions keep counting up. */
export async function resetData() {
  await testDb.execute(sql.raw(`truncate ${tables.join(", ")} restart identity cascade`));
}
