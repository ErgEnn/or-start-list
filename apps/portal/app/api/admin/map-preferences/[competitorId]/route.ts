import { NextResponse } from "next/server";
import { writeTx } from "@/lib/db";
import { updateMapPreference } from "@/lib/map-preferences";
import { adminRoute } from "@/lib/session";

// competitorId is the competitor's EOL code
type Params = { competitorId: string };

const notFound = () => NextResponse.json({ error: "Not found" }, { status: 404 });

export const PATCH = adminRoute<Params>(async (request, { params }) => {
  const body = (await request.json().catch(() => null)) as Record<string, unknown> | null;
  const change: { courseName?: string; waterproofMap?: boolean } = {};
  if (typeof body?.courseName === "string") {
    change.courseName = body.courseName.trim();
    if (!change.courseName) {
      return NextResponse.json({ error: "courseName cannot be empty" }, { status: 400 });
    }
  }
  if (typeof body?.waterproofMap === "boolean") {
    change.waterproofMap = body.waterproofMap;
  }
  if (Object.keys(change).length === 0) {
    return NextResponse.json({ error: "Nothing to change" }, { status: 400 });
  }
  return (await writeTx((tx) => updateMapPreference(tx, params.competitorId, change))) ? NextResponse.json({ ok: true }) : notFound();
});

export const DELETE = adminRoute<Params>(async (_request, { params }) =>
  (await writeTx((tx) => updateMapPreference(tx, params.competitorId, { deletedAt: new Date() })))
    ? NextResponse.json({ ok: true })
    : notFound(),
);
