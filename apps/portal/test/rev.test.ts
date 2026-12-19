import { eq, sql } from "drizzle-orm";
import { beforeEach, expect, it } from "vitest";
import { db, writeTx } from "@/lib/db";
import { competitionGroups, courses, events, reservedCodes } from "@/lib/db/schema";
import { changesSince } from "@/lib/sync/changes";
import { query, resetData } from "./harness";

beforeEach(resetData);

const course = (id: string) => db.select().from(courses).where(eq(courses.id, id)).then((rows) => rows[0]);

it("gives a new revision on insert, on a real update and on a soft delete, and on nothing else", async () => {
  const [event] = await writeTx((tx) => tx.insert(events).values({ name: "Neljapäevak", eventDate: "2026-12-19" }).returning());
  const [inserted] = await writeTx((tx) => tx.insert(courses).values({ eventId: event.id, name: "Lühike" }).returning());
  expect(inserted.rev).toBeGreaterThan(event.rev);

  await writeTx((tx) => tx.update(courses).set({ name: "Pikk" }).where(eq(courses.id, inserted.id)));
  const updated = await course(inserted.id);
  expect(updated.rev).toBeGreaterThan(inserted.rev);

  // the same values again: nothing for a tablet to hear about
  await writeTx((tx) => tx.update(courses).set({ name: "Pikk", lengthM: null }).where(eq(courses.id, inserted.id)));
  expect(await course(inserted.id)).toEqual(updated);

  // an upsert that changes nothing is also silent
  await writeTx((tx) =>
    tx
      .insert(courses)
      .values({ id: inserted.id, eventId: event.id, name: "Pikk" })
      .onConflictDoUpdate({ target: courses.id, set: { name: sql`excluded.name` } }),
  );
  expect(await course(inserted.id)).toEqual(updated);

  await writeTx((tx) => tx.update(courses).set({ deletedAt: new Date() }).where(eq(courses.id, inserted.id)));
  expect((await course(inserted.id)).rev).toBeGreaterThan(updated.rev);
});

it("never lets application code choose a revision", async () => {
  const [code] = await writeTx((tx) => tx.insert(reservedCodes).values({ code: "99001", rev: 5 }).returning());
  const [{ newest }] = await query<{ newest: string }>(sql`select last_value as newest from sync_rev`);
  expect(code.rev).toBe(Number(newest));
});

it("refuses to delete a downloaded row", async () => {
  await writeTx((tx) => tx.insert(reservedCodes).values({ code: "99001" }));
  await expect(db.delete(reservedCodes)).rejects.toThrow();
  expect(await db.select().from(reservedCodes)).toHaveLength(1);
});

it("pages through a lane giving each row once, lowest revision first", async () => {
  // a cursor above 0, so that the deleted course below is part of the download
  const [{ rev: start }] = await writeTx((tx) => tx.insert(reservedCodes).values({ code: "99001" }).returning());
  // rows of three tables, interleaved, some changed again so their revisions move
  const ids = await writeTx(async (tx) => {
    const created: string[] = [];
    for (let index = 0; index < 8; index++) {
      const [event] = await tx.insert(events).values({ name: `E${index}`, eventDate: "2026-12-19" }).returning();
      const [group] = await tx.insert(competitionGroups).values({ name: `G${index}`, priceCents: 100 }).returning();
      const [added] = await tx.insert(courses).values({ eventId: event.id, name: `C${index}` }).returning();
      created.push(event.id, group.id, added.id);
    }
    await tx.update(events).set({ name: "renamed" }).where(eq(events.name, "E2"));
    await tx.update(courses).set({ deletedAt: new Date() }).where(eq(courses.name, "C5"));
    return created;
  });

  const seen: { id: string; rev: number }[] = [];
  let since = start;
  for (let page = 0; ; page++) {
    const response = await changesSince(db, "core", since, 7);
    seen.push(...response.rows.map((row) => ({ id: (row.body as { id: string }).id, rev: row.rev })));
    expect(response.remaining).toBe(24 - seen.length);
    expect(response.more).toBe(response.remaining > 0);
    expect(response.next).toBe(response.rows.at(-1)?.rev ?? since);
    since = response.next;
    if (!response.more) {
      break;
    }
    expect(response.rows).toHaveLength(7);
    expect(page).toBeLessThan(10);
  }

  expect(seen).toHaveLength(24);
  expect(new Set(seen.map((row) => row.id))).toEqual(new Set(ids));
  expect(seen.map((row) => row.rev)).toEqual(seen.map((row) => row.rev).sort((a, b) => a - b));
  expect(await changesSince(db, "core", since, 7)).toMatchObject({ rows: [], next: since, more: false, remaining: 0 });
});
