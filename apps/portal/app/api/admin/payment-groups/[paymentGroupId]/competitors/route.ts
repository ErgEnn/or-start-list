import { NextResponse } from "next/server";
import { isUuid, writeTx } from "@/lib/db";
import { addMember } from "@/lib/payment-groups";
import { adminRoute } from "@/lib/session";

export const POST = adminRoute<{ paymentGroupId: string }>(async (request, { params }) => {
  const body = (await request.json().catch(() => null)) as { eolCode?: unknown } | null;
  const eolCode = typeof body?.eolCode === "string" ? body.eolCode.trim() : "";
  if (!eolCode) {
    return NextResponse.json({ error: "eolCode is required" }, { status: 400 });
  }
  if (!isUuid(params.paymentGroupId) || !(await writeTx((tx) => addMember(tx, params.paymentGroupId, eolCode)))) {
    return NextResponse.json({ error: "Payment group not found" }, { status: 404 });
  }
  return NextResponse.json({ ok: true }, { status: 201 });
});
