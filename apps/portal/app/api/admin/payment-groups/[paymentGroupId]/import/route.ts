import { NextResponse } from "next/server";
import { isUuid, writeTx } from "@/lib/db";
import { importMembers } from "@/lib/payment-groups";
import { adminRoute } from "@/lib/session";

// The file replaces the member list; `note` goes on the vouchers the file gives.
export const POST = adminRoute<{ paymentGroupId: string }>(async (request, { params, adminId }) => {
  const formData = await request.formData().catch(() => null);
  const file = formData?.get("file");
  if (!(file instanceof File)) {
    return NextResponse.json({ error: "No file provided" }, { status: 400 });
  }
  const csv = await file.text();
  const note = String(formData?.get("note") ?? "").trim().slice(0, 200) || null;

  const result = isUuid(params.paymentGroupId)
    ? await writeTx((tx) => importMembers(tx, params.paymentGroupId, csv, note, adminId))
    : { error: "not_found" as const };
  if (!("error" in result)) {
    return NextResponse.json({ ok: true, ...result });
  }
  if (result.error === "not_found") {
    return NextResponse.json({ error: "Payment group not found" }, { status: 404 });
  }
  return NextResponse.json(result, { status: 400 });
});
