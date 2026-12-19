import { and, desc, eq, gt, ne } from "drizzle-orm";
import { db, type Db } from "@/lib/db";
import { devices, importRuns } from "@/lib/db/schema";
import { importSourceCompetitorsCsv } from "@/lib/source-competitor-csv";
import { importSourceCompetitors } from "@/lib/source-competitors";

const TICK_MS = 60_000;
// also how soon a failed download is tried again
const CHECK_INTERVAL_MS = 5 * 60_000;
const DEVICE_ACTIVE_MS = 10 * 60_000;
const XML_TIME = "16:00";

// "2026-05-09 16:00" on a clock in Tallinn; these compare as text
const tallinn = new Intl.DateTimeFormat("sv-SE", { timeZone: "Europe/Tallinn", dateStyle: "short", timeStyle: "short" });

/**
 * Which downloads of the register are due. The CSV, while a tablet is in use: every five minutes.
 * The XML: once a day after 16:00 in Tallinn, and at once when it has never succeeded.
 */
export async function dueSourceCompetitorImports(db: Db, now = new Date()): Promise<Array<"xml" | "csv">> {
  const lastRun = async (source: "xml" | "csv", successful: boolean) =>
    (
      await db
        .select({ startedAt: importRuns.startedAt })
        .from(importRuns)
        .where(and(eq(importRuns.source, source), successful ? ne(importRuns.status, "failed") : undefined))
        .orderBy(desc(importRuns.id))
        .limit(1)
    )[0]?.startedAt;
  const checkedLately = async (source: "xml" | "csv") =>
    ((await lastRun(source, false))?.getTime() ?? 0) > now.getTime() - CHECK_INTERVAL_MS;

  const due: Array<"xml" | "csv"> = [];
  if (!(await checkedLately("xml"))) {
    const succeeded = await lastRun("xml", true);
    const todayAtFour = `${tallinn.format(now).slice(0, 10)} ${XML_TIME}`;
    if (!succeeded || (tallinn.format(now) >= todayAtFour && tallinn.format(succeeded) < todayAtFour)) {
      due.push("xml");
    }
  }
  if (!(await checkedLately("csv"))) {
    const [active] = await db
      .select({ id: devices.id })
      .from(devices)
      .where(and(eq(devices.status, "active"), gt(devices.lastSeenAt, new Date(now.getTime() - DEVICE_ACTIVE_MS))))
      .limit(1);
    if (active) {
      due.push("csv");
    }
  }
  return due;
}

async function tick() {
  for (const source of await dueSourceCompetitorImports(db)) {
    try {
      const run = await (source === "xml" ? importSourceCompetitors : importSourceCompetitorsCsv)(db, "scheduled");
      if (run.status === "ok") {
        console.log(
          `Competitor import (${source}): ${run.rowCount} people, ${run.changedCount} changed, ${run.removedCount} removed, ${run.correctionsResolved} corrections resolved.`,
        );
      }
    } catch (error) {
      console.error(`Competitor import (${source}) failed:`, error);
    }
  }
}

/** One timer for both downloads. The first tick, at start-up, catches up on a run that was missed. */
export function startSourceCompetitorImports() {
  // instrumentation can be loaded more than once in development
  const state = globalThis as typeof globalThis & { __sourceCompetitorImports?: ReturnType<typeof setInterval> };
  if (state.__sourceCompetitorImports) {
    return;
  }
  let running = false;
  const run = async () => {
    if (running) {
      return;
    }
    running = true;
    try {
      await tick();
    } catch (error) {
      console.error("Competitor import tick failed:", error);
    } finally {
      running = false;
    }
  };
  state.__sourceCompetitorImports = setInterval(run, TICK_MS);
  void run();
}
