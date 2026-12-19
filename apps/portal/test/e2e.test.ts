import { spawn } from "node:child_process";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { fileURLToPath } from "node:url";
import { expect, it } from "vitest";
import { GET as getChanges } from "@/app/api/sync/v1/changes/route";
import { POST as postEvents } from "@/app/api/sync/v1/events/route";
import { POST as pair } from "@/app/api/sync/v1/pair/route";
import { db } from "@/lib/db";
import { adminUsers, deviceEvents, registrations } from "@/lib/db/schema";
import { createDevice } from "@/lib/devices";
import { resetData } from "./harness";

// The real tablet sync client (Rust, crates/or-sync) against the real portal route handlers,
// over real HTTP. It needs cargo, so it only runs when asked for:  OR_E2E=1 pnpm test e2e

const repoRoot = fileURLToPath(new URL("../../..", import.meta.url));

const routes: Record<string, (request: Request) => Promise<Response>> = {
  "POST /api/sync/v1/pair": pair,
  "POST /api/sync/v1/events": postEvents,
  "GET /api/sync/v1/changes": getChanges,
};

it.skipIf(!process.env.OR_E2E)(
  "the Rust sync client pairs, uploads and downloads",
  async () => {
    await resetData();
    const [admin] = await db
      .insert(adminUsers)
      .values({ username: "admin", passwordHash: "x", passwordSalt: "x", displayName: "Admin" })
      .returning();
    const created = await createDevice(db, "Tahvel E2E", admin.id);
    expect(created).not.toBeNull();

    const server = createServer(async (req, res) => {
      const url = new URL(req.url ?? "/", "http://127.0.0.1");
      const handler = routes[`${req.method} ${url.pathname}`];
      if (!handler) {
        res.writeHead(404).end();
        return;
      }
      const chunks: Buffer[] = [];
      for await (const chunk of req) {
        chunks.push(chunk as Buffer);
      }
      const headers = new Headers();
      for (const [name, value] of Object.entries(req.headers)) {
        if (value !== undefined) {
          headers.set(name, Array.isArray(value) ? value.join(", ") : value);
        }
      }
      const response = await handler(
        new Request(url, { method: req.method, headers, body: req.method === "GET" ? undefined : Buffer.concat(chunks) }),
      );
      res.writeHead(response.status, Object.fromEntries(response.headers));
      res.end(Buffer.from(await response.arrayBuffer()));
    });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    const { port } = server.address() as AddressInfo;

    try {
      const exitCode = await new Promise<number | null>((resolve, reject) => {
        const child = spawn("cargo", ["test", "-p", "or-sync", "--test", "portal_e2e", "--", "--ignored", "--nocapture"], {
          cwd: repoRoot,
          stdio: "inherit",
          env: {
            ...process.env,
            CARGO_TARGET_DIR: `${repoRoot}target/sync`,
            OR_E2E_URL: `http://127.0.0.1:${port}`,
            OR_E2E_PAIRING_CODE: created!.pairingCode,
          },
        });
        child.on("error", reject);
        child.on("exit", resolve);
      });
      expect(exitCode).toBe(0);

      // What the tablet uploaded is stored, applied, and visible as a registration.
      const events = await db.select().from(deviceEvents);
      expect(events.length).toBeGreaterThan(0);
      expect(events.filter((event) => event.applyStatus !== "applied")).toEqual([]);
      expect((await db.select().from(registrations)).length).toBeGreaterThan(0);
    } finally {
      server.close();
    }
  },
  600_000,
);
