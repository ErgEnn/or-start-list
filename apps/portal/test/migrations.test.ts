import { readFileSync } from "node:fs";
import { getTableName, sql } from "drizzle-orm";
import { expect, it } from "vitest";
import { lanes } from "@/lib/sync/changes";
import { migrateTestDb, query } from "./harness";

it("applies to an empty database, and applying again changes nothing", async () => {
  // the harness has applied them once already
  await migrateTestDb();
  const journal = JSON.parse(readFileSync(new URL("../drizzle/meta/_journal.json", import.meta.url), "utf8"));
  const [applied] = await query<{ n: number }>(sql`select count(*)::int as n from drizzle.__drizzle_migrations`);
  expect(applied.n).toBe(journal.entries.length);
  expect(await query(sql`select epoch from sync_meta`)).toHaveLength(1);
});

it("gives every table with a rev column its triggers, and a place in a download lane", async () => {
  const revTables = await query<{ name: string; triggers: string[] }>(sql`
    select c.table_name::text as name,
           array(select tgname::text from pg_trigger
                 where tgrelid = c.table_name::regclass and not tgisinternal order by 1) as triggers
    from information_schema.columns c
    where c.table_schema = 'public' and c.column_name = 'rev'
    order by 1`);
  expect(revTables).toHaveLength(12);
  for (const table of revTables) {
    expect(table.triggers).toEqual([`${table.name}_no_delete`, `${table.name}_rev_ins`, `${table.name}_rev_upd`]);
  }

  const downloaded = Object.values(lanes)
    .flat()
    .map((collection) => getTableName(collection.table));
  expect(downloaded.sort()).toEqual(revTables.map((table) => table.name));
});
