import { NextResponse } from "next/server";
import { db, writeTx } from "@/lib/db";
import { createInfoPage, infoPageSchema, listInfoPages } from "@/lib/info-pages";
import { adminRoute } from "@/lib/session";

export const GET = adminRoute(async () => NextResponse.json({ infoPages: await listInfoPages(db) }));

export const POST = adminRoute(async (request) => {
  const parsed = infoPageSchema.safeParse(await request.json().catch(() => null));
  if (!parsed.success) {
    return NextResponse.json({ error: "Invalid payload" }, { status: 400 });
  }
  // parsed.data, not the body: the document without anything the schema does not list
  const page = await writeTx((tx) => createInfoPage(tx, parsed.data));
  return NextResponse.json({ ok: true, id: page.id }, { status: 201 });
});
