import { NextResponse } from "next/server";
import { db, isUuid, writeTx } from "@/lib/db";
import { deleteGroup, getGroup, parseGroupInput, updateGroup } from "@/lib/payment-groups";
import { adminRoute } from "@/lib/session";

type Params = { paymentGroupId: string };

const notFound = () => NextResponse.json({ error: "Payment group not found" }, { status: 404 });

export const GET = adminRoute<Params>(async (_request, { params }) => {
  const paymentGroup = isUuid(params.paymentGroupId) ? await getGroup(db, params.paymentGroupId) : null;
  return paymentGroup ? NextResponse.json({ paymentGroup }) : notFound();
});

export const PUT = adminRoute<Params>(async (request, { params }) => {
  const input = parseGroupInput(await request.json().catch(() => null));
  if (!input) {
    return NextResponse.json({ error: "Invalid payload" }, { status: 400 });
  }
  if (!isUuid(params.paymentGroupId) || !(await writeTx((tx) => updateGroup(tx, params.paymentGroupId, input)))) {
    return notFound();
  }
  return NextResponse.json({ ok: true });
});

export const DELETE = adminRoute<Params>(async (_request, { params }) => {
  if (!isUuid(params.paymentGroupId) || !(await writeTx((tx) => deleteGroup(tx, params.paymentGroupId)))) {
    return notFound();
  }
  return NextResponse.json({ ok: true });
});
