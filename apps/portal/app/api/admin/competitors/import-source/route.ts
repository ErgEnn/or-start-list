import { NextResponse } from "next/server";
import { db } from "@/lib/db";
import { adminRoute } from "@/lib/session";
import { getLatestSourceCompetitorImportStatus, importSourceCompetitors } from "@/lib/source-competitors";

export const GET = adminRoute(async () => NextResponse.json(await getLatestSourceCompetitorImportStatus(db)));

// "Import now": the full download of the register
export const POST = adminRoute(async () => {
  try {
    const imported = await importSourceCompetitors(db, "manual");
    return NextResponse.json({ ok: true, imported, status: { importedAt: imported.finishedAt?.toISOString() ?? null } });
  } catch (error) {
    console.error("Manual competitor import failed:", error);
    return NextResponse.json({ error: "The import failed" }, { status: 502 });
  }
});
