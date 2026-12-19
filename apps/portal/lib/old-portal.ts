import { sql } from "drizzle-orm";
import type { Db } from "@/lib/db";

// The previous version of the portal kept its tables in this same database, created at start-up
// and without a migration journal. Its data is not converted (docs/rewrite/design.md 1), and
// nothing is deleted: the old tables are set aside as they are in the schema `old_portal`, and the
// new schema starts empty in `public`.
//
// To go back to the old version:  drop schema public cascade; drop schema drizzle cascade;
//                                 alter schema old_portal rename to public;

/** Runs before the migrations. True when it set the old version's tables aside. */
export async function archiveOldPortal(db: Db): Promise<boolean> {
  const found = (await db.execute(sql`
    select to_regclass('drizzle.__drizzle_migrations') is null
       and exists (select from pg_tables where schemaname = 'public') as old
  `)) as unknown as { rows: Array<{ old: boolean }> };
  if (!found.rows[0].old) {
    return false;
  }
  await db.transaction(async (tx) => {
    await tx.execute(sql`alter schema public rename to old_portal`);
    await tx.execute(sql`create schema public`);
  });
  return true;
}

/** Runs after the migrations: the old version's admins keep their sign-in. */
export async function adoptOldAdmins(db: Db) {
  await db.execute(sql`
    insert into admin_users (username, password_hash, password_salt, display_name, created_at)
    select username, password_hash, password_salt, display_name, created_at from old_portal.admin_users
    on conflict (username) do nothing
  `);
}
