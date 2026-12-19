import { db } from "@/lib/db";
import { pairDevice } from "@/lib/devices";
import { stripNul } from "@/lib/sync/ingest";
import { pairRequestSchema, syncError } from "@/lib/sync/protocol";

// Failed attempts per address, in memory: enough to stop guessing at an 8-character code.
const MAX_FAILURES = 10;
const WINDOW_MS = 5 * 60 * 1000;
const failures = new Map<string, { count: number; resetAt: number }>();

// The last hop is the one our own reverse proxy added; earlier ones are whatever the client sent.
// Without a proxy every caller shares one bucket.
function addressOf(request: Request) {
  return request.headers.get("x-forwarded-for")?.split(",").at(-1)?.trim() || "unknown";
}

export async function POST(request: Request) {
  const now = Date.now();
  for (const [key, entry] of failures) {
    if (entry.resetAt <= now) {
      failures.delete(key);
    }
  }
  const address = addressOf(request);
  const blocked = failures.get(address);
  if (blocked && blocked.count >= MAX_FAILURES) {
    return syncError(429, "rate_limited", "Too many pairing attempts", {
      "Retry-After": String(Math.ceil((blocked.resetAt - now) / 1000)),
    });
  }

  const body = pairRequestSchema.safeParse(await request.json().catch(() => null));
  if (!body.success) {
    return syncError(400, "bad_request", "Malformed pairing request");
  }

  const paired = await pairDevice(db, body.data.code, stripNul(body.data.app));
  if (!paired) {
    const entry = failures.get(address) ?? { count: 0, resetAt: now + WINDOW_MS };
    entry.count += 1;
    failures.set(address, entry);
    // the same answer for a wrong, a used and an expired code
    return syncError(400, "pairing_invalid", "Wrong or expired pairing code");
  }
  return Response.json(paired);
}
