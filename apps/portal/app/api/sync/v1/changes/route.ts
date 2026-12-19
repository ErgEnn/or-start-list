import { gzipSync } from "node:zlib";
import { z } from "zod";
import { db } from "@/lib/db";
import { authenticateDevice } from "@/lib/devices";
import { changesSince } from "@/lib/sync/changes";
import { laneSchema, syncError } from "@/lib/sync/protocol";

// protocol.md 5.1
const querySchema = z.object({
  lane: laneSchema,
  since: z.coerce.number().int().nonnegative().safe().default(0),
  limit: z.coerce.number().int().min(1).max(5000).default(1000),
});

export async function GET(request: Request) {
  const device = await authenticateDevice(db, request.headers.get("authorization"));
  if (!device) {
    return syncError(401, "unauthorized", "Unknown or revoked device token");
  }

  const query = querySchema.safeParse(Object.fromEntries(new URL(request.url).searchParams));
  if (!query.success) {
    const issue = query.error.issues[0];
    return syncError(400, "bad_request", `${issue.path.join(".")}: ${issue.message}`);
  }
  const body = JSON.stringify(await changesSince(db, query.data.lane, query.data.since, query.data.limit));
  const headers = { "content-type": "application/json", vary: "Accept-Encoding" };
  // Next compresses pages but not what a route handler returns, and a page of the directory is about 1 MB.
  if (body.length > 1024 && /\bgzip\b/.test(request.headers.get("accept-encoding") ?? "")) {
    return new Response(gzipSync(body), { headers: { ...headers, "content-encoding": "gzip" } });
  }
  return new Response(body, { headers });
}
