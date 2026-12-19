import { NextResponse } from "next/server";
import { db, writeTx } from "@/lib/db";
import { createEvent, listEvents, parseEventInput } from "@/lib/events";
import { adminRoute } from "@/lib/session";

export const GET = adminRoute(async () => NextResponse.json(await listEvents(db)));

export const POST = adminRoute(async (request) => {
  const input = parseEventInput(await request.json().catch(() => null));
  if (!input) {
    return NextResponse.json({ error: "name and date are required" }, { status: 400 });
  }
  const event = await writeTx((tx) => createEvent(tx, input));
  return NextResponse.json({ ok: true, event }, { status: 201 });
});
