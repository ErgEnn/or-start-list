import { NextResponse } from "next/server";
import { db, writeTx } from "@/lib/db";
import { listMapPreferences, saveMapPreference } from "@/lib/map-preferences";
import { adminRoute } from "@/lib/session";

export const GET = adminRoute(async () => NextResponse.json({ mapPreferences: await listMapPreferences(db) }));

export const POST = adminRoute(async (request) => {
  const body = (await request.json().catch(() => null)) as Record<string, unknown> | null;
  const eolCode = typeof body?.eolCode === "string" ? body.eolCode.trim() : "";
  const courseName = typeof body?.courseName === "string" ? body.courseName.trim() : "";
  if (!eolCode) {
    return NextResponse.json({ error: "eolCode is required" }, { status: 400 });
  }
  await writeTx((tx) => saveMapPreference(tx, eolCode, courseName, body?.waterproofMap === true));
  return NextResponse.json({ ok: true }, { status: 201 });
});
