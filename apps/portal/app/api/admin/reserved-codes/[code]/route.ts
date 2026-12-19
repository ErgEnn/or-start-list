import { NextResponse } from "next/server";
import { writeTx } from "@/lib/db";
import { removeReservedCode } from "@/lib/reserved-codes";
import { adminRoute } from "@/lib/session";

export const DELETE = adminRoute<{ code: string }>(async (_request, { params }) => {
  if (!(await writeTx((tx) => removeReservedCode(tx, params.code)))) {
    return NextResponse.json({ error: "Reserved code not found" }, { status: 404 });
  }
  return NextResponse.json({ ok: true });
});
