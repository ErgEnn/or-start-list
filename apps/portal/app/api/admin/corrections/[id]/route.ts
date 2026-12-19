import { NextResponse } from "next/server";
import { dismissCorrection } from "@/lib/corrections";
import { isUuid, writeTx } from "@/lib/db";
import { adminRoute } from "@/lib/session";

// Dismiss: the desk was wrong, the register's value counts again.
export const DELETE = adminRoute<{ id: string }>(async (_request, { params, adminId }) => {
  if (!isUuid(params.id) || !(await writeTx((tx) => dismissCorrection(tx, params.id, adminId)))) {
    return NextResponse.json({ error: "No such open correction" }, { status: 404 });
  }
  return NextResponse.json({ ok: true });
});
