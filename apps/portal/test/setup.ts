import { afterAll, vi } from "vitest";
import { closeTestDb } from "./harness";

// Everything under test reaches the database through lib/db.ts, which reads this module.
vi.mock("@/lib/db/connection", async () => ({ connection: (await import("./harness")).testDb }));

// next-auth does not load outside Next. Tests set the session with vi.mocked(auth).
vi.mock("@/auth", () => ({ auth: vi.fn(async () => null) }));

afterAll(() => closeTestDb());
