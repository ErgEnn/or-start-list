import { NextResponse } from "next/server";
import { listCorrections, listDeskAdded } from "@/lib/corrections";
import { db } from "@/lib/db";
import { adminRoute } from "@/lib/session";

// ?tab=open (default) | new | history
export const GET = adminRoute(async (request) => {
  const tab = request.nextUrl.searchParams.get("tab");
  const rows = tab === "new" ? await listDeskAdded(db) : await listCorrections(db, tab === "history" ? "history" : "open");
  return NextResponse.json({ rows });
});
