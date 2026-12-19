import { NextResponse } from "next/server";
import { competitionGroupSchema, createCompetitionGroup, listCompetitionGroups } from "@/lib/competition-groups";
import { db, writeTx } from "@/lib/db";
import { adminRoute } from "@/lib/session";

export const GET = adminRoute(async () => NextResponse.json({ competitionGroups: await listCompetitionGroups(db) }));

export const POST = adminRoute(async (request) => {
  const parsed = competitionGroupSchema.safeParse(await request.json().catch(() => null));
  if (!parsed.success) {
    return NextResponse.json({ error: "Invalid payload" }, { status: 400 });
  }
  const created = await writeTx((tx) => createCompetitionGroup(tx, parsed.data));
  if (!created) {
    return NextResponse.json({ error: "Competition group already exists" }, { status: 409 });
  }
  return NextResponse.json({ ok: true, id: created.id }, { status: 201 });
});
