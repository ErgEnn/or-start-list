import { fileURLToPath } from "node:url";
import { PGlite } from "@electric-sql/pglite";
import { sql } from "drizzle-orm";
import { drizzle } from "drizzle-orm/pglite";
import { migrate } from "drizzle-orm/pglite/migrator";
import { expect, it } from "vitest";
import type { Db } from "@/lib/db";
import { adoptOldAdmins, archiveOldPortal } from "@/lib/old-portal";

const migrationsFolder = fileURLToPath(new URL("../drizzle", import.meta.url));

it("the first start on the old version's database sets its tables aside and keeps the admins", async () => {
  // its own database: the shared one is already migrated
  const client = new PGlite();
  const db = drizzle(client) as unknown as Db;
  const query = async <T>(text: string) => ((await db.execute(sql.raw(text))) as unknown as { rows: T[] }).rows;

  expect(await archiveOldPortal(db)).toBe(false); // an empty database is not an old one

  // as the old version's createSchema() made them
  await query(`create table admin_users (id text primary key, username text not null unique, password_hash text not null,
    password_salt text not null, display_name text not null, created_at timestamptz not null default now(), updated_at timestamptz not null default now())`);
  await query(`create table competitors (id text primary key, eol_number text not null)`);
  await query(`insert into admin_users (id, username, password_hash, password_salt, display_name) values ('a1', 'mari', 'hash', 'salt', 'Mari')`);
  await query(`insert into competitors values ('c1', '10452')`);

  expect(await archiveOldPortal(db)).toBe(true);
  await migrate(db as never, { migrationsFolder });
  await adoptOldAdmins(db);

  expect(await query(`select id, eol_number from old_portal.competitors`)).toEqual([{ id: "c1", eol_number: "10452" }]);
  expect(await query(`select eol_code from competitors`)).toEqual([]);
  expect(await query(`select username, password_hash, password_salt, display_name from admin_users`)).toEqual([
    { username: "mari", password_hash: "hash", password_salt: "salt", display_name: "Mari" },
  ]);

  // every later start leaves everything alone
  expect(await archiveOldPortal(db)).toBe(false);
  await client.close();
});
