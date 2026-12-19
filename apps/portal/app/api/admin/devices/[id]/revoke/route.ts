import { NextResponse } from "next/server";
import { db, isUuid } from "@/lib/db";
import { revokeDevice } from "@/lib/devices";
import { adminRoute } from "@/lib/session";

export const POST = adminRoute<{ id: string }>(async (_request, { params, adminId }) => {
  if (!isUuid(params.id) || !(await revokeDevice(db, params.id, adminId))) {
    return NextResponse.json({ error: "Device not found" }, { status: 404 });
  }
  return NextResponse.json({ ok: true });
});
