import { NextResponse } from "next/server";
import { db } from "@/lib/db";
import { listSyncProblems } from "@/lib/devices";
import { adminRoute } from "@/lib/session";

export const GET = adminRoute(async () => NextResponse.json({ problems: await listSyncProblems(db) }));
