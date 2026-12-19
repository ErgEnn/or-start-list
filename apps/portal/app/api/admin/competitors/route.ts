import { NextResponse } from "next/server";
import { searchCompetitors } from "@/lib/competitors";
import { db } from "@/lib/db";
import { adminRoute } from "@/lib/session";

const MAX_LIMIT = 200;

// ?q=&limit=&offset=
export const GET = adminRoute(async (request) => {
  const params = request.nextUrl.searchParams;
  const number = (name: string, fallback: number) => {
    const value = Number.parseInt(params.get(name) ?? "", 10);
    return Number.isNaN(value) || value < 0 ? fallback : value;
  };
  return NextResponse.json(
    await searchCompetitors(db, {
      q: (params.get("q") ?? "").slice(0, 200),
      limit: Math.min(Math.max(number("limit", 50), 1), MAX_LIMIT),
      offset: number("offset", 0),
    }),
  );
});
