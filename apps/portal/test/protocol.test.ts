import { readdirSync, readFileSync } from "node:fs";
import { expect, it } from "vitest";
import type { ZodTypeAny } from "zod";
import { lanes } from "@/lib/sync/changes";
import {
  changesResponseSchema,
  errorSchema,
  eventPayloadSchemas,
  pairRequestSchema,
  pairResponseSchema,
  pushRequestSchema,
  pushResponseSchema,
  type EventType,
  type Lane,
} from "@/lib/sync/protocol";

// protocol/fixtures is the contract's test data: the tablet's Rust tests read the same files.
const fixtures = new URL("../../../protocol/fixtures/", import.meta.url);

const schemas: Record<string, ZodTypeAny> = {
  "changes.core.json": changesResponseSchema,
  "changes.directory.json": changesResponseSchema,
  "changes.registrations.json": changesResponseSchema,
  "error.json": errorSchema,
  "pair.request.json": pairRequestSchema,
  "pair.response.json": pairResponseSchema,
  "push.request.json": pushRequestSchema,
  "push.response.json": pushResponseSchema,
};

// The schemas drop fields they do not know. So "parses, and comes out equal to what went in"
// means: every field is known, present and of the right type, i.e. a strict parse.
function expectExact(schema: ZodTypeAny, value: unknown) {
  expect(schema.parse(value)).toEqual(value);
}

const files = readdirSync(fixtures).filter((name) => name.endsWith(".json"));

it("has a schema for every fixture", () => {
  expect(files.sort()).toEqual(Object.keys(schemas).sort());
});

it.each(files)("%s matches its schema exactly", (name) => {
  const fixture = JSON.parse(readFileSync(new URL(name, fixtures), "utf8"));
  expectExact(schemas[name], fixture);

  // the envelope leaves the payload open; each payload has its own schema
  if (name === "push.request.json") {
    expect(new Set(fixture.events.map((event: { type: string }) => event.type))).toEqual(
      new Set(Object.keys(eventPayloadSchemas)),
    );
    for (const event of fixture.events) {
      expectExact(eventPayloadSchemas[event.type as EventType], event.payload);
    }
  }
  if (name.startsWith("changes.")) {
    const collections = lanes[name.split(".")[1] as Lane].map((collection) => collection.c);
    for (const row of fixture.rows) {
      expect(collections).toContain(row.c);
    }
  }
});

it("has an example of every collection among the fixtures", () => {
  const seen = files
    .filter((name) => name.startsWith("changes."))
    .flatMap((name) => JSON.parse(readFileSync(new URL(name, fixtures), "utf8")).rows.map((row: { c: string }) => row.c));
  const all = Object.values(lanes)
    .flat()
    .map((collection) => collection.c);
  expect(new Set(seen)).toEqual(new Set(all));
});
