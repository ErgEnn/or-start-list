import { readdirSync } from "node:fs";
import { NextRequest } from "next/server";
import { expect, it } from "vitest";

// Every handler under app/api/admin, found by file name: a new route is covered without touching this test.
const root = new URL("../app/api/admin/", import.meta.url);
const routes = readdirSync(root, { recursive: true, encoding: "utf8" }).filter((file) => file.endsWith("route.ts"));

it("finds the admin routes", () => {
  expect(routes.length).toBeGreaterThan(10);
});

it.each(routes)("%s answers 401 without a session", async (file) => {
  const route: Record<string, unknown> = await import(/* @vite-ignore */ new URL(file, root).pathname);
  const handlers = ["GET", "POST", "PUT", "PATCH", "DELETE"].filter((method) => typeof route[method] === "function");
  expect(handlers.length).toBeGreaterThan(0);
  for (const method of handlers) {
    const handler = route[method] as (request: NextRequest, context: { params: Promise<object> }) => Promise<Response>;
    const body = method === "GET" ? undefined : "{}";
    const response = await handler(new NextRequest("http://portal/api/admin", { method, body }), { params: Promise.resolve({}) });
    expect(response.status, method).toBe(401);
  }
});
