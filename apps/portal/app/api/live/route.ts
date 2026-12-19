import { NextResponse } from "next/server";
import { db } from "@/lib/db";
import { liveCount } from "@/lib/events";

export const dynamic = "force-dynamic";

function todayInTallinn() {
  // "en-CA" formats as YYYY-MM-DD, matching the `date` column representation.
  return new Intl.DateTimeFormat("en-CA", { timeZone: "Europe/Tallinn" }).format(new Date());
}

// Public, for the screen at the finish (app/live/page.tsx).
export async function GET() {
  try {
    return NextResponse.json(await liveCount(db, todayInTallinn()));
  } catch {
    // never a count of 0: the page keeps its last value and marks it stale
    return NextResponse.json({ error: "Database unavailable" }, { status: 503 });
  }
}
