import { NextResponse } from "next/server";
import { isUuid, writeTx } from "@/lib/db";
import { attachVoucher, giveVouchers, MAX_VOUCHERS_AT_ONCE, removeUnusedVoucher } from "@/lib/payment-groups";
import { adminRoute } from "@/lib/session";

// competitorId is the competitor's EOL code
type Params = { paymentGroupId: string; competitorId: string };

const notFound = () => NextResponse.json({ error: "Not found" }, { status: 404 });

// Gives the competitor `count` vouchers (default 1). With `eventId` it instead settles their
// registration at that event: gives one voucher and attaches it.
export const POST = adminRoute<Params>(async (request, { params, adminId }) => {
  const body = (await request.json().catch(() => null)) as { count?: unknown; note?: unknown; eventId?: unknown } | null;
  const { paymentGroupId, competitorId } = params;
  if (!isUuid(paymentGroupId)) {
    return notFound();
  }

  const eventId = body?.eventId;
  if (eventId !== undefined) {
    if (typeof eventId !== "string" || !isUuid(eventId)) {
      return NextResponse.json({ error: "Invalid eventId" }, { status: 400 });
    }
    const attached = await writeTx((tx) => attachVoucher(tx, paymentGroupId, competitorId, eventId, adminId));
    return attached ? NextResponse.json({ ok: true }, { status: 201 }) : notFound();
  }

  const count = body?.count ?? 1;
  const note = typeof body?.note === "string" ? body.note.trim().slice(0, 200) || null : null;
  if (typeof count !== "number" || !Number.isInteger(count) || count < 1 || count > MAX_VOUCHERS_AT_ONCE) {
    return NextResponse.json({ error: "Invalid count" }, { status: 400 });
  }
  const given = await writeTx((tx) => giveVouchers(tx, paymentGroupId, competitorId, count, note, adminId));
  return given ? NextResponse.json({ ok: true }, { status: 201 }) : notFound();
});

// Removes one unused voucher. A used one stays: 409 when the competitor has none unused.
export const DELETE = adminRoute<Params>(async (_request, { params }) => {
  const { paymentGroupId, competitorId } = params;
  if (!isUuid(paymentGroupId)) {
    return notFound();
  }
  const removed = await writeTx((tx) => removeUnusedVoucher(tx, paymentGroupId, competitorId));
  return removed ? NextResponse.json({ ok: true }) : NextResponse.json({ error: "No unused voucher" }, { status: 409 });
});
