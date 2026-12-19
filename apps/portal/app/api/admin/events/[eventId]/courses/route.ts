import { NextResponse } from "next/server";
import { db, isUuid, writeTx } from "@/lib/db";
import { getEvent, listCourses, saveCourses, type CourseInput } from "@/lib/events";
import { adminRoute } from "@/lib/session";

type Params = { eventId: string };

const notFound = () => NextResponse.json({ error: "Event not found" }, { status: 404 });
const badRequest = (error: string) => NextResponse.json({ error }, { status: 400 });

function parseOptionalInt(value: unknown): number | null | "invalid" {
  if (value === null || value === undefined || value === "") {
    return null;
  }
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0) {
    return "invalid";
  }
  return value;
}

export const GET = adminRoute<Params>(async (_request, { params }) => {
  if (!isUuid(params.eventId) || !(await getEvent(db, params.eventId))) {
    return notFound();
  }
  return NextResponse.json({ courses: await listCourses(db, params.eventId) });
});

// The whole list at once: its order is the courses' order, and a course left out is removed.
export const PUT = adminRoute<Params>(async (request, { params }) => {
  const body = (await request.json().catch(() => null)) as { courses?: unknown } | null;
  if (!Array.isArray(body?.courses)) {
    return badRequest("courses must be an array");
  }

  const items: CourseInput[] = [];
  const seenIds = new Set<string>();
  for (const item of body.courses as Array<Record<string, unknown> | null>) {
    const name = typeof item?.name === "string" ? item.name.trim() : "";
    if (!name) {
      return badRequest("course name is required");
    }
    const lengthM = parseOptionalInt(item?.lengthM);
    if (lengthM === "invalid") {
      return badRequest("lengthM must be a non-negative whole number of metres");
    }
    const points = parseOptionalInt(item?.points);
    if (points === "invalid") {
      return badRequest("points must be a non-negative integer");
    }
    // no id, or one that cannot be a course: a new course
    const id = typeof item?.id === "string" && isUuid(item.id) ? item.id : null;
    if (id && seenIds.has(id)) {
      return badRequest("duplicate course id in request");
    }
    if (id) {
      seenIds.add(id);
    }
    items.push({ id, name, lengthM, points });
  }

  const courses = isUuid(params.eventId) ? await writeTx((tx) => saveCourses(tx, params.eventId, items)) : null;
  return courses ? NextResponse.json({ ok: true, courses }) : notFound();
});
