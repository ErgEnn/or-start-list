import { NextResponse } from "next/server";
import { db, isUuid } from "@/lib/db";
import { issuePairingCode } from "@/lib/devices";
import { adminRoute } from "@/lib/session";

export const POST = adminRoute<{ id: string }>(async (_request, { params, adminId }) => {
  const code = isUuid(params.id) ? await issuePairingCode(db, params.id, adminId) : null;
  if (!code) {
    return NextResponse.json({ error: "Device not found" }, { status: 404 });
  }
  return NextResponse.json(code);
});
