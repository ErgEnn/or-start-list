import { NextResponse } from "next/server";
import { competitionGroupSchema, deleteCompetitionGroup, updateCompetitionGroup } from "@/lib/competition-groups";
import { isUuid, writeTx } from "@/lib/db";
import { adminRoute } from "@/lib/session";

type Params = { id: string };

const notFound = () => NextResponse.json({ error: "Competition group not found" }, { status: 404 });

export const PUT = adminRoute<Params>(async (request, { params }) => {
  const parsed = competitionGroupSchema.safeParse(await request.json().catch(() => null));
  if (!parsed.success) {
    return NextResponse.json({ error: "Invalid payload" }, { status: 400 });
  }
  const updated = isUuid(params.id) ? await writeTx((tx) => updateCompetitionGroup(tx, params.id, parsed.data)) : "not_found";
  if (updated === "conflict") {
    return NextResponse.json({ error: "Competition group already exists" }, { status: 409 });
  }
  return updated === "ok" ? NextResponse.json({ ok: true }) : notFound();
});

export const DELETE = adminRoute<Params>(async (_request, { params }) => {
  const deleted = isUuid(params.id) && (await writeTx((tx) => deleteCompetitionGroup(tx, params.id)));
  return deleted ? NextResponse.json({ ok: true }) : notFound();
});
