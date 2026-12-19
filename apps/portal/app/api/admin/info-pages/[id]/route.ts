import { NextResponse } from "next/server";
import { isUuid, writeTx } from "@/lib/db";
import { deleteInfoPage, infoPageSchema, updateInfoPage } from "@/lib/info-pages";
import { adminRoute } from "@/lib/session";

type Params = { id: string };

const notFound = () => NextResponse.json({ error: "Info page not found" }, { status: 404 });

export const PUT = adminRoute<Params>(async (request, { params }) => {
  const parsed = infoPageSchema.safeParse(await request.json().catch(() => null));
  if (!parsed.success) {
    return NextResponse.json({ error: "Invalid payload" }, { status: 400 });
  }
  const updated = isUuid(params.id) && (await writeTx((tx) => updateInfoPage(tx, params.id, parsed.data)));
  return updated ? NextResponse.json({ ok: true }) : notFound();
});

export const DELETE = adminRoute<Params>(async (_request, { params }) => {
  const deleted = isUuid(params.id) && (await writeTx((tx) => deleteInfoPage(tx, params.id)));
  return deleted ? NextResponse.json({ ok: true }) : notFound();
});
