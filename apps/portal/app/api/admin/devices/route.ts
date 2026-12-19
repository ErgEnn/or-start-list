import { NextResponse } from "next/server";
import { db } from "@/lib/db";
import { createDevice, listDevices } from "@/lib/devices";
import { adminRoute } from "@/lib/session";

export const GET = adminRoute(async () => NextResponse.json({ devices: await listDevices(db) }));

export const POST = adminRoute(async (request, { adminId }) => {
  const body = (await request.json().catch(() => null)) as { name?: unknown } | null;
  const name = typeof body?.name === "string" ? body.name.trim() : "";
  if (!name || name.length > 100) {
    return NextResponse.json({ error: "name is required" }, { status: 400 });
  }

  const created = await createDevice(db, name, adminId);
  if (!created) {
    return NextResponse.json({ error: "A device with this name already exists" }, { status: 409 });
  }
  // the only time the pairing code leaves the server
  return NextResponse.json(created, { status: 201 });
});
