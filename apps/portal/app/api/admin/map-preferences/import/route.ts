import { NextResponse } from "next/server";
import { writeTx } from "@/lib/db";
import { importMapPreferences } from "@/lib/map-preferences";
import { adminRoute } from "@/lib/session";

// The file replaces the whole list.
export const POST = adminRoute(async (request) => {
  const file = (await request.formData().catch(() => null))?.get("file");
  if (!(file instanceof File)) {
    return NextResponse.json({ error: "No file provided" }, { status: 400 });
  }
  const csv = await file.text();
  const result = await writeTx((tx) => importMapPreferences(tx, csv));
  return "error" in result ? NextResponse.json(result, { status: 400 }) : NextResponse.json({ ok: true, ...result });
});
