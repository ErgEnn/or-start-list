import { createHash } from "node:crypto";
import { gunzipSync, inflateSync } from "node:zlib";
import { and, desc, eq, inArray, isNotNull, isNull, ne, sql } from "drizzle-orm";
import { XMLParser } from "fast-xml-parser";
import { resolveAgreedCorrections } from "@/lib/corrections";
import { writeTx, type Db } from "@/lib/db";
import { competitors, importRuns } from "@/lib/db/schema";

type UnknownMap = Record<string, unknown>;
type TextLike = string | number | boolean;
export const DB_BATCH_SIZE = 1000;

type EolTextNode = { "#text"?: TextLike };
type EolPersonName = {
  Family?: TextLike | EolTextNode;
  Given?: TextLike | EolTextNode | Array<TextLike | EolTextNode>;
};
type EolPerson = {
  PersonName?: EolPersonName;
  PersonId?: TextLike | EolTextNode;
  BirthDate?: { Date?: TextLike | EolTextNode } | TextLike | EolTextNode;
  Sex?: TextLike | EolTextNode;
  Gender?: TextLike | EolTextNode;
  "@_sex"?: TextLike;
  "@_gender"?: TextLike;
};
type EolCCard = {
  CCardId?: TextLike | EolTextNode | Array<TextLike | EolTextNode>;
};
type EolCompetitor = {
  Person?: EolPerson;
  PersonId?: TextLike | EolTextNode;
  Club?: { ShortName?: TextLike | EolTextNode; Name?: TextLike | EolTextNode };
  ClubId?: TextLike | EolTextNode;
  CCard?: EolCCard | EolCCard[];
};
type EolCompetitorList = {
  Competitor?: EolCompetitor | EolCompetitor[];
};
type EolRoot = {
  CompetitorList?: EolCompetitorList;
  CompressedData?: TextLike | EolTextNode;
};

export type SourceCompetitorRow = {
  eolCode: string;
  firstName: string;
  lastName: string;
  gender?: "male" | "female";
  dob?: string;
  club?: string;
  siCards?: string[];
};

export type SourceCompetitorImportTrigger = "manual" | "scheduled";

export type SourceCompetitorImportStatus = {
  /** when the register was last checked successfully */
  importedAt: string | null;
};

/** One of the register's two downloads. */
export type SourceCompetitorFeed = {
  /** "xml": everybody, with clubs and SI cards. "csv": names, gender and birth date only, cheap enough to poll. */
  source: "xml" | "csv";
  download: (fetchImpl: typeof fetch) => Promise<string>;
  parse: (body: string) => SourceCompetitorRow[];
};

const DEFAULT_SOURCE_URL = "https://app.orienteerumine.ee/eteenused/xml_eolcodes.php?utf";
export const DOWNLOAD_TIMEOUT_MS = 60_000;

export const SOURCE_COMPETITOR_URL = process.env.COMPETITOR_SOURCE_URL ?? DEFAULT_SOURCE_URL;

function readText(value: unknown): string | undefined {
  if (typeof value === "string") {
    const text = value.trim();
    return text.length > 0 ? text : undefined;
  }
  if (typeof value === "number" || typeof value === "boolean") {
    return String(value);
  }
  if (value && typeof value === "object" && "#text" in (value as UnknownMap)) {
    const text = (value as UnknownMap)["#text"];
    if (typeof text !== "string" && typeof text !== "number" && typeof text !== "boolean") {
      return undefined;
    }
    const normalized = String(text).trim();
    return normalized.length > 0 ? normalized : undefined;
  }
  return undefined;
}

function asArray<T>(value: T | T[] | undefined): T[] {
  if (!value) {
    return [];
  }
  return Array.isArray(value) ? value : [value];
}

export function chunked<T>(items: T[], size: number): T[][] {
  if (items.length === 0) {
    return [];
  }

  const chunks: T[][] = [];
  for (let i = 0; i < items.length; i += size) {
    chunks.push(items.slice(i, i + size));
  }
  return chunks;
}

export function normalizeDob(value: string | undefined): string | undefined {
  if (!value) {
    return undefined;
  }

  // Keep only valid YYYY-MM-DD calendar dates; discard placeholders like 1993-00-00.
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!match) {
    return undefined;
  }

  const year = Number.parseInt(match[1], 10);
  const month = Number.parseInt(match[2], 10);
  const day = Number.parseInt(match[3], 10);
  if (month < 1 || month > 12 || day < 1 || day > 31) {
    return undefined;
  }

  const date = new Date(Date.UTC(year, month - 1, day));
  if (
    date.getUTCFullYear() !== year ||
    date.getUTCMonth() !== month - 1 ||
    date.getUTCDate() !== day
  ) {
    return undefined;
  }

  return value;
}

export function normalizeGender(value: string | undefined): "male" | "female" | undefined {
  if (!value) {
    return undefined;
  }

  switch (value.trim().toLowerCase()) {
    case "m":
    case "male":
    case "man":
      return "male";
    case "n": // "naine" (Estonian for woman)
    case "f":
    case "female":
    case "woman":
      return "female";
    default:
      return undefined;
  }
}

function toSourceCompetitor(node: EolCompetitor): SourceCompetitorRow | null {
  const personOrId = node.Person ?? node.PersonId;
  const person =
    typeof personOrId === "object" && personOrId !== null
      ? (personOrId as EolPerson)
      : ({ PersonId: personOrId } as EolPerson);
  const personName = person.PersonName ?? {};

  const eolCode = readText(person.PersonId);
  const firstName = readText(Array.isArray(personName.Given) ? personName.Given[0] : personName.Given);
  const lastName = readText(personName.Family);
  if (!eolCode || !firstName || !lastName) {
    return null;
  }

  const gender =
    normalizeGender(readText(person.Sex)) ??
    normalizeGender(readText(person.Gender)) ??
    normalizeGender(person["@_sex"]?.toString()) ??
    normalizeGender(person["@_gender"]?.toString()) ??
    undefined;
  const rawDob =
    readText((person.BirthDate as UnknownMap | undefined)?.Date) ??
    readText(person.BirthDate) ??
    undefined;
  const dob = normalizeDob(rawDob);
  const club =
    readText((node.Club as UnknownMap | undefined)?.ShortName) ??
    readText((node.Club as UnknownMap | undefined)?.Name) ??
    readText(node.ClubId) ??
    undefined;
  const siCards = asArray(node.CCard)
    .flatMap((ccard) => asArray(ccard.CCardId))
    .map((cardId) => readText(cardId))
    .filter((cardId): cardId is string => Boolean(cardId));

  return {
    eolCode,
    firstName,
    lastName,
    gender,
    dob,
    club,
    siCards: [...new Set(siCards)],
  };
}

function maybeGunzip(bytes: Buffer, headers: Headers) {
  const contentType = headers.get("content-type") ?? "";
  const contentEncoding = headers.get("content-encoding") ?? "";
  const hasGzipHeader = bytes.length > 2 && bytes[0] === 0x1f && bytes[1] === 0x8b;
  if (hasGzipHeader || contentType.includes("gzip") || contentEncoding.includes("gzip")) {
    try {
      return gunzipSync(bytes);
    } catch {
      // Some runtimes already decompress response bodies before exposing bytes.
      return bytes;
    }
  }
  return bytes;
}

export async function downloadSourceCompetitorXml(fetchImpl: typeof fetch = fetch) {
  const response = await fetchImpl(SOURCE_COMPETITOR_URL, { cache: "no-store", signal: AbortSignal.timeout(DOWNLOAD_TIMEOUT_MS) });
  if (!response.ok) {
    throw new Error(`Failed to download source competitors XML: ${response.status}`);
  }

  const compressed = Buffer.from(await response.arrayBuffer());
  const xmlBytes = maybeGunzip(compressed, response.headers);
  return xmlBytes.toString("utf8");
}

export function parseSourceCompetitorsXml(xml: string): SourceCompetitorRow[] {
  const parser = new XMLParser({
    ignoreAttributes: false,
    attributeNamePrefix: "@_",
    allowBooleanAttributes: true,
    parseTagValue: false,
  });

  const root = resolveCompetitorRoot(parser, xml);
  const nodes = root.CompetitorList
    ? asArray(root.CompetitorList.Competitor)
    : asArray((root as EolCompetitorList).Competitor);

  const deduped = new Map<string, SourceCompetitorRow>();
  for (const node of nodes) {
    const row = toSourceCompetitor(node);
    if (row) {
      deduped.set(row.eolCode, row);
    }
  }

  return [...deduped.values()];
}

function resolveCompetitorRoot(parser: XMLParser, xml: string): EolRoot {
  const first = parser.parse(xml) as EolRoot;
  if (first.CompetitorList) {
    return first;
  }

  const chunks = extractCompressedDataChunks(first);
  if (!chunks) {
    return first;
  }

  const decompressedXml = chunks.map(decompressChunk).join("");
  const second = parser.parse(decompressedXml) as EolRoot;
  return second;
}

function extractCompressedDataChunks(root: EolRoot): string[] | undefined {
  const node = root.CompressedData;
  if (!node) {
    return undefined;
  }

  // Single text node: <CompressedData>base64...</CompressedData>
  const text = readText(node);
  if (text) {
    return [text];
  }

  if (typeof node === "object" && node !== null) {
    const obj = node as UnknownMap;

    // Single text with attributes: <CompressedData ver="...">base64...</CompressedData>
    const directText = readText(obj["#text"]);
    if (directText) {
      return [directText];
    }

    // Chunked format: <CompressedData><Data from="0">base64</Data><Data from="1">base64</Data>...</CompressedData>
    if (obj.Data) {
      const dataNodes = asArray(obj.Data as UnknownMap | UnknownMap[]);
      const chunks: string[] = [];
      for (const dataNode of dataNodes) {
        const chunkText = readText(dataNode);
        if (chunkText) {
          chunks.push(chunkText);
        }
      }
      if (chunks.length > 0) {
        return chunks;
      }
    }
  }

  return undefined;
}

function decompressChunk(base64Payload: string): string {
  const compact = base64Payload.replace(/\s+/g, "");
  const bytes = Buffer.from(compact, "base64");
  try {
    return inflateSync(bytes).toString("utf8");
  } catch {
    return gunzipSync(bytes).toString("utf8");
  }
}

const OWNED_BY_CSV = ["firstName", "lastName", "gender", "birthDate"] as const;
const OWNED_BY_XML = [...OWNED_BY_CSV, "club", "siCards"] as const;

/**
 * Brings the directory in line with one download of the register and records the run in
 * import_runs. Each feed compares and writes only the columns it owns, so a run that finds nothing
 * new writes nothing and tablets download nothing. The differences are worked out before the
 * write transaction is opened: it holds the portal-wide write lock.
 */
export async function runSourceCompetitorImport(
  db: Db,
  feed: SourceCompetitorFeed,
  trigger: SourceCompetitorImportTrigger,
  fetchImpl: typeof fetch = fetch,
) {
  const run = { source: feed.source, trigger, startedAt: new Date() };
  const record = async (result: Omit<typeof importRuns.$inferInsert, "source" | "trigger">) =>
    (await db.insert(importRuns).values({ ...run, ...result, finishedAt: new Date() }).returning())[0];

  try {
    const body = await feed.download(fetchImpl);
    const bodySha256 = createHash("sha256").update(body).digest("hex");
    const [last] = await db
      .select({ bodySha256: importRuns.bodySha256 })
      .from(importRuns)
      .where(and(eq(importRuns.source, feed.source), ne(importRuns.status, "failed")))
      .orderBy(desc(importRuns.id))
      .limit(1);
    if (last?.bodySha256 === bodySha256) {
      return await record({ status: "unchanged", bodySha256 });
    }

    const full = feed.source === "xml";
    const owned: readonly (typeof OWNED_BY_XML)[number][] = full ? OWNED_BY_XML : OWNED_BY_CSV;
    const incoming = feed.parse(body).map((row) => ({
      eolCode: row.eolCode,
      firstName: row.firstName,
      lastName: row.lastName,
      gender: row.gender ?? null,
      birthDate: row.dob ?? null,
      ...(full ? { club: row.club ?? "", siCards: row.siCards ?? [] } : {}),
    }));
    if (incoming.length === 0) {
      throw new Error("The register returned no competitors");
    }

    const existing = await db
      .select({
        eolCode: competitors.eolCode,
        firstName: competitors.firstName,
        lastName: competitors.lastName,
        gender: competitors.gender,
        birthDate: competitors.birthDate,
        club: competitors.club,
        siCards: competitors.siCards,
        sourceFirstSeenAt: competitors.sourceFirstSeenAt,
        deletedAt: competitors.deletedAt,
      })
      .from(competitors);
    const byCode = new Map(existing.map((row) => [row.eolCode, row]));
    // new, back in the register, added at a desk before the register had them, or different
    const changed = incoming.filter((row) => {
      const old = byCode.get(row.eolCode);
      return !old || old.deletedAt || !old.sourceFirstSeenAt || owned.some((key) => String(old[key]) !== String(row[key]));
    });

    // Only the full list can say who has left the register. People added at a desk were never in it.
    let missing: string[] = [];
    if (full) {
      const inRegister = existing.filter((row) => !row.deletedAt && row.sourceFirstSeenAt);
      if (incoming.length >= inRegister.length * 0.9) {
        const codes = new Set(incoming.map((row) => row.eolCode));
        missing = inRegister.filter((row) => !codes.has(row.eolCode)).map((row) => row.eolCode);
      } else {
        // a download cut short must not empty the directory
        console.warn(`Competitor import: ${incoming.length} people against ${inRegister.length} known; nobody is removed.`);
      }
    }

    const excluded = (key: (typeof owned)[number]) => sql`excluded.${sql.identifier(competitors[key].name)}`;
    const counts = await writeTx(async (tx) => {
      const now = new Date();
      let changedCount = 0;
      for (const batch of chunked(changed, DB_BATCH_SIZE)) {
        const written = await tx
          .insert(competitors)
          .values(batch.map((row) => ({ ...row, sourceFirstSeenAt: now })))
          .onConflictDoUpdate({
            target: competitors.eolCode,
            set: {
              ...Object.fromEntries(owned.map((key) => [key, excluded(key)])),
              sourceFirstSeenAt: sql`coalesce(${competitors.sourceFirstSeenAt}, excluded.source_first_seen_at)`,
              deletedAt: null,
            },
            // the row may have changed since it was compared
            setWhere: sql`${competitors.deletedAt} is not null or ${competitors.sourceFirstSeenAt} is null or ${sql.join(
              owned.map((key) => sql`${competitors[key]} is distinct from ${excluded(key)}`),
              sql` or `,
            )}`,
          })
          .returning({ eolCode: competitors.eolCode });
        changedCount += written.length;
      }

      let removedCount = 0;
      for (const batch of chunked(missing, DB_BATCH_SIZE)) {
        const removed = await tx
          .update(competitors)
          .set({ deletedAt: now })
          .where(and(inArray(competitors.eolCode, batch), isNull(competitors.deletedAt), isNotNull(competitors.sourceFirstSeenAt)))
          .returning({ eolCode: competitors.eolCode });
        removedCount += removed.length;
      }

      return { changedCount, removedCount, correctionsResolved: await resolveAgreedCorrections(tx) };
    });
    return await record({ status: "ok", bodySha256, rowCount: incoming.length, ...counts });
  } catch (error) {
    // the run is on record even when the database is the thing that failed
    await record({ status: "failed", error: String(error instanceof Error ? error.message : error).slice(0, 2000) }).catch(() => undefined);
    throw error;
  }
}

export function importSourceCompetitors(
  db: Db,
  trigger: SourceCompetitorImportTrigger = "manual",
  fetchImpl: typeof fetch = fetch,
) {
  const feed = { source: "xml" as const, download: downloadSourceCompetitorXml, parse: parseSourceCompetitorsXml };
  return runSourceCompetitorImport(db, feed, trigger, fetchImpl);
}

export async function getLatestSourceCompetitorImportStatus(db: Db): Promise<SourceCompetitorImportStatus> {
  const [last] = await db
    .select({ finishedAt: importRuns.finishedAt })
    .from(importRuns)
    .where(ne(importRuns.status, "failed"))
    .orderBy(desc(importRuns.id))
    .limit(1);
  return { importedAt: last?.finishedAt?.toISOString() ?? null };
}
