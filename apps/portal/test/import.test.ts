import { randomUUID } from "node:crypto";
import { deflateSync, gzipSync } from "node:zlib";
import { asc, eq } from "drizzle-orm";
import { beforeEach, expect, it } from "vitest";
import { db, writeTx } from "@/lib/db";
import { competitorCorrections, competitors, devices, importRuns } from "@/lib/db/schema";
import { importSourceCompetitorsCsv } from "@/lib/source-competitor-csv";
import { dueSourceCompetitorImports } from "@/lib/source-competitor-scheduler";
import { getLatestSourceCompetitorImportStatus, importSourceCompetitors } from "@/lib/source-competitors";
import { ingestEvents } from "@/lib/sync/ingest";
import { resetData } from "./harness";

// The register is never downloaded here: every import gets its answer from `serve`.

type Person = { id: string; given: string; family: string; sex?: string; born?: string; club?: string; cards?: string[] };

const MARI: Person = { id: "10452", given: "Mari", family: "Tamm", sex: "N", born: "1987-04-12", club: "OK Ilves", cards: ["8001234", "2087654"] };
// a placeholder date, and no club name
const JYRI: Person = { id: "10453", given: "Jüri", family: "Õunapuu", sex: "M", born: "1993-00-00" };

const xml = (people: Person[]) => `<?xml version="1.0" encoding="UTF-8"?>
<CompetitorList>
${people
  .map(
    (person) => `<Competitor>
  <Person sex="${person.sex ?? ""}">
    <PersonName><Family>${person.family}</Family><Given>${person.given}</Given></PersonName>
    <PersonId>${person.id}</PersonId>
    <BirthDate><Date>${person.born ?? ""}</Date></BirthDate>
  </Person>
  ${person.club ? `<Club><ShortName>${person.club}</ShortName></Club>` : "<ClubId>77</ClubId>"}
  ${(person.cards ?? []).map((card) => `<CCard><CCardId>${card}</CCardId></CCard>`).join("")}
</Competitor>`,
  )
  .join("\n")}
<Competitor><Person><PersonId>10499</PersonId></Person></Competitor>
</CompetitorList>`;

// code;last;first;club;gender;dob;group
const csv = (lines: string[]) => [...lines, ";Nimetu;Kood;;;;", ""].join("\n");

let lastRequest: RequestInit | undefined;
const serve = (body: string | Uint8Array, status = 200) =>
  (async (_url: unknown, init?: RequestInit) => {
    lastRequest = init;
    return new Response(body as BodyInit, { status });
  }) as typeof fetch;

const importXml = (people: Person[]) => importSourceCompetitors(db, "manual", serve(xml(people)));
const importCsv = (lines: string[]) => importSourceCompetitorsCsv(db, "scheduled", serve(csv(lines)));
const directory = () => db.select().from(competitors).orderBy(asc(competitors.eolCode));
const competitor = async (eolCode: string) => (await db.select().from(competitors).where(eq(competitors.eolCode, eolCode)))[0];
const corrections = () =>
  db
    .select({
      eolCode: competitorCorrections.eolCode,
      field: competitorCorrections.field,
      status: competitorCorrections.status,
      resolvedBy: competitorCorrections.resolvedBy,
    })
    .from(competitorCorrections)
    .orderBy(asc(competitorCorrections.eolCode), asc(competitorCorrections.field));

let deviceId: string;
let seq = 0;
let streamId: string;
const fromDesk = (type: string, payload: Record<string, unknown>) =>
  writeTx((tx) => ingestEvents(tx, deviceId, streamId, [{ id: randomUUID(), seq: ++seq, atMs: Date.now(), type, payload }]));

beforeEach(async () => {
  await resetData();
  [{ id: deviceId }] = await db.insert(devices).values({ name: "Tahvel 1" }).returning();
  seq = 0;
  streamId = randomUUID();
});

it("imports the XML register: plain, gzipped and in compressed chunks", async () => {
  const run = await importXml([MARI, JYRI]);
  expect(run).toMatchObject({
    source: "xml",
    trigger: "manual",
    status: "ok",
    rowCount: 2,
    changedCount: 2,
    removedCount: 0,
    correctionsResolved: 0,
    error: null,
  });
  expect(run.bodySha256).toMatch(/^[0-9a-f]{64}$/);
  expect(lastRequest?.signal).toBeInstanceOf(AbortSignal);

  const stored = await directory();
  expect(stored).toMatchObject([
    { eolCode: "10452", firstName: "Mari", lastName: "Tamm", gender: "female", birthDate: "1987-04-12", club: "OK Ilves", siCards: ["8001234", "2087654"], deletedAt: null },
    // 1993-00-00 is no date; the club has only an id
    { eolCode: "10453", firstName: "Jüri", lastName: "Õunapuu", gender: "male", birthDate: null, club: "77", siCards: [] },
  ]);
  expect(stored.every((row) => row.sourceFirstSeenAt)).toBe(true);

  // The same list gzipped is the same body: nothing is even compared.
  const gzipped = await importSourceCompetitors(db, "scheduled", serve(gzipSync(xml([MARI, JYRI]))));
  expect(gzipped).toMatchObject({ status: "unchanged", trigger: "scheduled", bodySha256: run.bodySha256 });

  // The "zip" form of the download: deflated pieces in base64. Read, compared, nothing written.
  const text = xml([MARI, JYRI]);
  const pieces = [text.slice(0, 200), text.slice(200)].map(
    (piece, index) => `<Data from="${index}">${deflateSync(piece).toString("base64")}</Data>`,
  );
  const chunked = await importSourceCompetitors(db, "manual", serve(`<CompressedData>${pieces.join("")}</CompressedData>`));
  expect(chunked).toMatchObject({ status: "ok", rowCount: 2, changedCount: 0 });

  // no row was written again, so tablets download nothing
  expect(await directory()).toEqual(stored);
});

it("imports the CSV: names, gender and birth date, never club or cards, and removes nobody", async () => {
  await importXml([MARI, JYRI]);
  const before = await directory();

  const lines = ["10452;Tamm-Kask;Mari;Teine Klubi;N;1987-04-13;N35", "10453;Õunapuu;Jüri;-;M;1993-00-00;M21", "10455;Kask;Liis;X;-;-;N21"];
  expect(await importCsv(lines)).toMatchObject({ source: "csv", status: "ok", rowCount: 3, changedCount: 2, removedCount: 0 });

  const after = await directory();
  expect(after[0]).toMatchObject({ lastName: "Tamm-Kask", gender: "female", birthDate: "1987-04-13", club: "OK Ilves", siCards: ["8001234", "2087654"] });
  expect(after[0].rev).toBeGreaterThan(before[0].rev);
  // nothing the CSV owns differs: not written, no new rev
  expect(after[1]).toEqual(before[1]);
  expect(after[2]).toMatchObject({ eolCode: "10455", firstName: "Liis", lastName: "Kask", gender: null, birthDate: null, club: "", siCards: [] });
  expect(after[2].sourceFirstSeenAt).not.toBeNull();

  expect(await importCsv(lines)).toMatchObject({ status: "unchanged" });
  // a CSV without Jüri says nothing about him
  expect(await importCsv([lines[0]])).toMatchObject({ status: "ok", changedCount: 0, removedCount: 0 });
  expect(await directory()).toEqual(after);
});

it("removes people who left the register, unless the list looks cut short", async () => {
  const people = Array.from({ length: 20 }, (_, index) => ({ id: String(200 + index), given: "Nimi", family: `Pere${index}` }));
  await importXml(people);
  // somebody added at a desk was never in the register and is not removed from it
  await fromDesk("competitor.added", { competitorId: "99001", birthYear: null, gender: null, reserved: false });

  // 19 of 20: one person left
  expect(await importXml(people.slice(1))).toMatchObject({ status: "ok", changedCount: 0, removedCount: 1 });
  expect((await competitor("200")).deletedAt).not.toBeNull();
  expect((await competitor("99001")).deletedAt).toBeNull();
  const removedRev = (await competitor("200")).rev;

  // 10 of 19 is under nine in ten: a broken download, nobody is removed
  expect(await importXml(people.slice(10))).toMatchObject({ status: "ok", removedCount: 0 });
  expect((await directory()).filter((row) => row.deletedAt).map((row) => row.eolCode)).toEqual(["200"]);

  // and somebody who comes back is in the directory again
  expect(await importXml(people)).toMatchObject({ changedCount: 1, removedCount: 0 });
  expect(await competitor("200")).toMatchObject({ deletedAt: null });
  expect((await competitor("200")).rev).toBeGreaterThan(removedRev);
});

it("resolves the corrections the register now agrees with, a year alone included", async () => {
  await importXml([MARI, JYRI, { id: "10460", given: "Liis", family: "Kask", sex: "N", born: "2001-02-03" }]);
  await fromDesk("competitor.corrected", { competitorId: "10452", gender: "male", birth: "1988" });
  await fromDesk("competitor.corrected", { competitorId: "10453", gender: null, birth: "1993-06-07" });
  await fromDesk("competitor.corrected", { competitorId: "10460", gender: null, birth: "2002" });
  expect((await corrections()).map((row) => row.status)).toEqual(["open", "open", "open", "open"]);

  // the federation fixed Mari's record; Jüri's still has no date
  const run = await importXml([{ ...MARI, sex: "M", born: "1988-05-01" }, JYRI, { id: "10460", given: "Liis", family: "Kask", sex: "N", born: "2001-02-03" }]);
  expect(run).toMatchObject({ changedCount: 1, correctionsResolved: 2 });
  expect(await corrections()).toEqual([
    { eolCode: "10452", field: "birth", status: "resolved", resolvedBy: "import" },
    { eolCode: "10452", field: "gender", status: "resolved", resolvedBy: "import" },
    { eolCode: "10453", field: "birth", status: "open", resolvedBy: null },
    { eolCode: "10460", field: "birth", status: "open", resolvedBy: null },
  ]);

  // the CSV resolves too, within minutes during an event
  expect(await importCsv(["10460;Kask;Liis;-;N;2002-02-03;N21"])).toMatchObject({ changedCount: 1, correctionsResolved: 1 });
  expect((await corrections())[3]).toMatchObject({ eolCode: "10460", status: "resolved", resolvedBy: "import" });
});

it("adopts a competitor added at a desk once the register has them", async () => {
  await fromDesk("competitor.added", { competitorId: "99001", birthYear: 2012, gender: "female", reserved: false });
  await fromDesk("competitor.added", { competitorId: "99002", birthYear: 2010, gender: "male", reserved: false });
  expect(await competitor("99001")).toMatchObject({ firstName: "", sourceFirstSeenAt: null });

  const run = await importXml([
    MARI,
    { id: "99001", given: "Kärt", family: "Kuusk", sex: "N", born: "2012-03-04", club: "OK Ilves" },
    // the register disagrees with the desk about the year
    { id: "99002", given: "Karl", family: "Mänd", sex: "M", born: "2011-09-09" },
  ]);
  expect(run).toMatchObject({ rowCount: 3, changedCount: 3, correctionsResolved: 3 });
  expect(await competitor("99001")).toMatchObject({ firstName: "Kärt", lastName: "Kuusk", gender: "female", birthDate: "2012-03-04", club: "OK Ilves" });
  expect((await competitor("99001")).sourceFirstSeenAt).not.toBeNull();
  expect(await corrections()).toEqual([
    { eolCode: "99001", field: "birth", status: "resolved", resolvedBy: "import" },
    { eolCode: "99001", field: "gender", status: "resolved", resolvedBy: "import" },
    { eolCode: "99002", field: "birth", status: "open", resolvedBy: null },
    { eolCode: "99002", field: "gender", status: "resolved", resolvedBy: "import" },
  ]);
});

it("records a failed run and leaves the directory alone", async () => {
  await importXml([MARI, JYRI]);
  const before = await directory();
  const succeededAt = (await getLatestSourceCompetitorImportStatus(db)).importedAt;
  expect(succeededAt).not.toBeNull();

  await expect(importSourceCompetitors(db, "scheduled", serve("Service Unavailable", 503))).rejects.toThrow("503");
  // an error page that answers 200 has nobody in it
  await expect(importSourceCompetitors(db, "scheduled", serve("<html><body>Hooldus</body></html>"))).rejects.toThrow("no competitors");
  await expect(importSourceCompetitorsCsv(db, "scheduled", serve("", 200))).rejects.toThrow("no competitors");

  const runs = await db.select().from(importRuns).orderBy(asc(importRuns.id));
  expect(runs.map((run) => [run.source, run.status])).toEqual([
    ["xml", "ok"],
    ["xml", "failed"],
    ["xml", "failed"],
    ["csv", "failed"],
  ]);
  expect(runs[1].error).toContain("503");
  expect(runs.every((run) => run.finishedAt)).toBe(true);
  expect(await directory()).toEqual(before);
  expect((await getLatestSourceCompetitorImportStatus(db)).importedAt).toBe(succeededAt);

  // the failed bodies were not remembered: the same list again is still "unchanged" against the last good run
  expect(await importXml([MARI, JYRI])).toMatchObject({ status: "unchanged" });
});

it("knows which download is due", async () => {
  // 2026-05-09 16:00 in Tallinn (UTC+3 in summer)
  const four = new Date("2026-05-09T13:00:00Z").getTime();
  const minutes = (count: number) => count * 60_000;
  const due = (at: number) => dueSourceCompetitorImports(db, new Date(at));
  const ran = (source: "xml" | "csv", status: "ok" | "unchanged" | "failed", at: number) =>
    db.insert(importRuns).values({ source, trigger: "scheduled", status, startedAt: new Date(at), finishedAt: new Date(at) });

  // never succeeded: at once, whatever the time. A failure is tried again after five minutes.
  expect(await due(four - minutes(600))).toEqual(["xml"]);
  await ran("xml", "failed", four - minutes(600));
  expect(await due(four - minutes(597))).toEqual([]);
  expect(await due(four - minutes(594))).toEqual(["xml"]);

  // succeeded this morning: next at 16:00, once
  await ran("xml", "ok", four - minutes(590));
  expect(await due(four - minutes(1))).toEqual([]);
  expect(await due(four)).toEqual(["xml"]);
  await ran("xml", "unchanged", four + minutes(1));
  expect(await due(four + minutes(300))).toEqual([]);
  // the next day (Tallinn): not before 16:00
  expect(await due(four + minutes(24 * 60 - 1))).toEqual([]);
  expect(await due(four + minutes(24 * 60))).toEqual(["xml"]);

  // the CSV only while a tablet is in use, every five minutes
  await ran("xml", "ok", four + minutes(24 * 60));
  const later = four + minutes(25 * 60);
  await db.update(devices).set({ status: "active", lastSeenAt: new Date(later - minutes(11)) });
  expect(await due(later)).toEqual([]);
  await db.update(devices).set({ lastSeenAt: new Date(later - minutes(2)) });
  expect(await due(later)).toEqual(["csv"]);
  await ran("csv", "unchanged", later);
  expect(await due(later + minutes(4))).toEqual([]);
  await db.update(devices).set({ lastSeenAt: new Date(later + minutes(5)) });
  expect(await due(later + minutes(6))).toEqual(["csv"]);
});
