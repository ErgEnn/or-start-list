import { NextResponse } from "next/server";
import { db, writeTx } from "@/lib/db";
import { createGroup, listGroups, parseGroupInput } from "@/lib/payment-groups";
import { adminRoute } from "@/lib/session";

export const GET = adminRoute(async () => NextResponse.json({ paymentGroups: await listGroups(db) }));

export const POST = adminRoute(async (request) => {
  const input = parseGroupInput(await request.json().catch(() => null));
  if (!input) {
    return NextResponse.json({ error: "Invalid payload" }, { status: 400 });
  }
  const paymentGroupId = await writeTx((tx) => createGroup(tx, input));
  return NextResponse.json({ ok: true, paymentGroupId }, { status: 201 });
});
