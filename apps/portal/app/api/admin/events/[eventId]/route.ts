import { NextResponse } from "next/server";
import { db, isUuid, writeTx } from "@/lib/db";
import { deleteEvent, eventRegistrations, getEvent, parseEventInput, updateEvent } from "@/lib/events";
import { adminRoute } from "@/lib/session";

type Params = { eventId: string };

const notFound = () => NextResponse.json({ error: "Event not found" }, { status: 404 });

export const GET = adminRoute<Params>(async (_request, { params }) => {
  const event = isUuid(params.eventId) ? await getEvent(db, params.eventId) : null;
  if (!event) {
    return notFound();
  }
  return NextResponse.json({ event, ...(await eventRegistrations(db, event.id)) });
});

export const PATCH = adminRoute<Params>(async (request, { params }) => {
  const input = parseEventInput(await request.json().catch(() => null));
  if (!input) {
    return NextResponse.json({ error: "name and date are required" }, { status: 400 });
  }
  const event = isUuid(params.eventId) ? await writeTx((tx) => updateEvent(tx, params.eventId, input)) : null;
  return event ? NextResponse.json({ ok: true, event }) : notFound();
});

// a soft delete: the registrations stay, and POST …/restore brings the event back
export const DELETE = adminRoute<Params>(async (_request, { params, adminId }) => {
  const deleted = isUuid(params.eventId) && (await writeTx((tx) => deleteEvent(tx, params.eventId, adminId)));
  return deleted ? NextResponse.json({ ok: true }) : notFound();
});
