import { NextResponse } from "next/server";
import { db, writeTx } from "@/lib/db";
import { addReservedCodes, listReservedCodes } from "@/lib/reserved-codes";
import { adminRoute } from "@/lib/session";

export const GET = adminRoute(async () => NextResponse.json({ reservedCodes: await listReservedCodes(db) }));

export const POST = adminRoute(async (request) => {
  const body = (await request.json().catch(() => null)) as { code?: unknown } | null;
  const code = typeof body?.code === "string" ? body.code.trim() : "";
  if (!code) {
    return NextResponse.json({ error: "Invalid payload" }, { status: 400 });
  }
  if ((await writeTx((tx) => addReservedCodes(tx, [code]))).length === 0) {
    return NextResponse.json({ error: "Code already exists" }, { status: 409 });
  }
  return NextResponse.json({ ok: true, code }, { status: 201 });
});

// Bulk import: codes already on the list are skipped.
export const PUT = adminRoute(async (request) => {
  const body = (await request.json().catch(() => null)) as { codes?: unknown } | null;
  if (!Array.isArray(body?.codes)) {
    return NextResponse.json({ error: "Invalid payload" }, { status: 400 });
  }
  const codes = body.codes.map((code: unknown) => (typeof code === "string" ? code.trim() : "")).filter(Boolean);
  if (codes.length === 0) {
    return NextResponse.json({ error: "No valid codes provided" }, { status: 400 });
  }
  const added = await writeTx((tx) => addReservedCodes(tx, codes));
  return NextResponse.json({ ok: true, importedCount: added.length, totalCount: codes.length }, { status: 201 });
});
