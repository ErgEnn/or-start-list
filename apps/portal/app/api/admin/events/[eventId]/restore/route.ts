import { NextResponse } from "next/server";
import { isUuid, writeTx } from "@/lib/db";
import { restoreEvent } from "@/lib/events";
import { adminRoute } from "@/lib/session";

export const POST = adminRoute<{ eventId: string }>(async (_request, { params, adminId }) => {
  if (!isUuid(params.eventId) || !(await writeTx((tx) => restoreEvent(tx, params.eventId, adminId)))) {
    return NextResponse.json({ error: "Event not found" }, { status: 404 });
  }
  return NextResponse.json({ ok: true });
});
