import type { Db } from "@/lib/db";
import {
  DOWNLOAD_TIMEOUT_MS,
  normalizeDob,
  normalizeGender,
  runSourceCompetitorImport,
  type SourceCompetitorRow,
  type SourceCompetitorImportTrigger,
} from "@/lib/source-competitors";

const DEFAULT_CSV_SOURCE_URL = "https://app.orienteerumine.ee/eteenused/csv_eolcodes.php";
export const SOURCE_COMPETITOR_CSV_URL = process.env.COMPETITOR_CSV_SOURCE_URL ?? DEFAULT_CSV_SOURCE_URL;

export async function downloadSourceCompetitorCsv(fetchImpl: typeof fetch = fetch): Promise<string> {
  const response = await fetchImpl(SOURCE_COMPETITOR_CSV_URL, { cache: "no-store", signal: AbortSignal.timeout(DOWNLOAD_TIMEOUT_MS) });
  if (!response.ok) {
    throw new Error(`Failed to download source competitors CSV: ${response.status}`);
  }
  return response.text();
}

export function parseSourceCompetitorsCsv(csv: string): SourceCompetitorRow[] {
  const deduped = new Map<string, SourceCompetitorRow>();

  for (const line of csv.split("\n")) {
    const trimmed = line.trim();
    if (!trimmed) continue;

    const fields = trimmed.split(";");
    if (fields.length < 6) continue;

    const eolCode = fields[0].trim();
    const lastName = fields[1].trim();
    const firstName = fields[2].trim();
    // fields[3] = club: ignored, the XML download owns clubs
    const rawGender = fields[4].trim();
    const rawDob = fields[5].trim();
    // fields[6] = comp_group — ignored

    if (!eolCode || !firstName || !lastName) continue;

    const gender = rawGender === "-" ? undefined : normalizeGender(rawGender);
    const dob = rawDob === "-" ? undefined : normalizeDob(rawDob);

    deduped.set(eolCode, {
      eolCode,
      firstName,
      lastName,
      gender,
      dob,
    });
  }

  return [...deduped.values()];
}

export function importSourceCompetitorsCsv(
  db: Db,
  trigger: SourceCompetitorImportTrigger = "scheduled",
  fetchImpl: typeof fetch = fetch,
) {
  const feed = { source: "csv" as const, download: downloadSourceCompetitorCsv, parse: parseSourceCompetitorsCsv };
  return runSourceCompetitorImport(db, feed, trigger, fetchImpl);
}
