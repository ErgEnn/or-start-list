import { eq } from "drizzle-orm";
import { db, writeTx, type Db } from "@/lib/db";
import { devices } from "@/lib/db/schema";
import { authenticateDevice } from "@/lib/devices";
import { syncHeads } from "@/lib/sync/changes";
import { ingestEvents, StreamForkedError, stripNul } from "@/lib/sync/ingest";
import { pushRequestSchema, syncError, type PushResponse } from "@/lib/sync/protocol";

// protocol.md 4
const MAX_EVENTS = 200;
const MAX_BYTES = 256 * 1024;

export async function POST(request: Request) {
  const device = await authenticateDevice(db, request.headers.get("authorization"));
  if (!device) {
    return syncError(401, "unauthorized", "Unknown or revoked device token");
  }

  const tooLarge = () => syncError(413, "batch_too_large", `At most ${MAX_EVENTS} events and ${MAX_BYTES} bytes per request`);
  if (Number(request.headers.get("content-length")) > MAX_BYTES) {
    return tooLarge();
  }
  const raw = await request.arrayBuffer();
  if (raw.byteLength > MAX_BYTES) {
    return tooLarge();
  }
  let json: unknown;
  try {
    json = JSON.parse(new TextDecoder().decode(raw));
  } catch {
    return syncError(400, "bad_request", "The body is not JSON");
  }
  const parsed = pushRequestSchema.safeParse(json);
  if (!parsed.success) {
    const issue = parsed.error.issues[0];
    return syncError(400, "bad_request", `${issue.path.join(".")}: ${issue.message}`);
  }
  // PostgreSQL text cannot hold NUL; one in lastError or app would fail every upload from that tablet
  const body = stripNul(parsed.data);
  if (body.events.length > MAX_EVENTS) {
    return tooLarge();
  }

  // The request is also the heartbeat. Outside the transaction, so a fork still records it.
  await db
    .update(devices)
    .set({
      appVersion: body.app.version,
      platform: body.app.os,
      pendingCount: body.pending,
      lastError: body.lastError?.slice(0, 2000) ?? null,
    })
    .where(eq(devices.id, device.id));

  const upload = async (tx: Db): Promise<PushResponse> => ({
    ackedSeq: await ingestEvents(tx, device.id, body.streamId, body.events),
    serverTimeMs: Date.now(),
    // read after applying, in the same transaction: the tablet sees there is something to download
    ...(await syncHeads(tx)),
  });
  try {
    // An idle heartbeat writes nothing, so it does not wait behind the write lock.
    return Response.json(body.events.length > 0 ? await writeTx(upload) : await upload(db));
  } catch (error) {
    if (error instanceof StreamForkedError) {
      return syncError(409, "stream_forked", "The events differ from the ones stored for this stream");
    }
    throw error;
  }
}
