import { NextResponse } from "next/server";
import { isUuid, writeTx } from "@/lib/db";
import { isCents, removeMembers, setMemberPrice } from "@/lib/payment-groups";
import { adminRoute } from "@/lib/session";

// competitorId is the competitor's EOL code
type Params = { paymentGroupId: string; competitorId: string };

const notFound = () => NextResponse.json({ error: "Not found" }, { status: 404 });

export const PATCH = adminRoute<Params>(async (request, { params }) => {
  const body = (await request.json().catch(() => null)) as { priceOverrideCents?: unknown } | null;
  const price = body?.priceOverrideCents ?? null;
  if (price !== null && !isCents(price)) {
    return NextResponse.json({ error: "Invalid price" }, { status: 400 });
  }
  const { paymentGroupId, competitorId } = params;
  if (!isUuid(paymentGroupId) || !(await writeTx((tx) => setMemberPrice(tx, paymentGroupId, competitorId, price)))) {
    return notFound();
  }
  return NextResponse.json({ ok: true });
});

// Also removes the competitor's unused vouchers; used ones stay as history.
export const DELETE = adminRoute<Params>(async (_request, { params }) => {
  const { paymentGroupId, competitorId } = params;
  if (!isUuid(paymentGroupId) || (await writeTx((tx) => removeMembers(tx, paymentGroupId, [competitorId]))) === 0) {
    return notFound();
  }
  return NextResponse.json({ ok: true });
});
