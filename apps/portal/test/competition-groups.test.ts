import { beforeEach, expect, it } from "vitest";
import {
  competitionGroupSchema,
  createCompetitionGroup,
  deleteCompetitionGroup,
  listCompetitionGroups,
  updateCompetitionGroup,
} from "@/lib/competition-groups";
import { db, writeTx } from "@/lib/db";
import { resetData } from "./harness";

beforeEach(resetData);

const group = (name: string, priceCents = 1200) => competitionGroupSchema.parse({ name, priceCents });

it("validates a competition group: cents, optional gender and birth years", () => {
  expect(competitionGroupSchema.parse({ name: " M21 ", gender: "male", minBirthYear: 1990, maxBirthYear: 2005, priceCents: 1250 })).toEqual({
    name: "M21",
    gender: "male",
    minBirthYear: 1990,
    maxBirthYear: 2005,
    priceCents: 1250,
  });
  expect(group("Avatud")).toEqual({ name: "Avatud", gender: null, minBirthYear: null, maxBirthYear: null, priceCents: 1200 });
  for (const bad of [
    { name: "", priceCents: 0 },
    { name: "x", priceCents: 12.5 },
    { name: "x", priceCents: -1 },
    { name: "x", price: 12 },
    { name: "x", priceCents: 0, gender: "other" },
    { name: "x", priceCents: 0, minBirthYear: 2005, maxBirthYear: 1990 },
    null,
  ]) {
    expect(competitionGroupSchema.safeParse(bad).success, JSON.stringify(bad)).toBe(false);
  }
});

it("keeps names unique among the groups that are not deleted", async () => {
  const m21 = (await writeTx((tx) => createCompetitionGroup(tx, group("M21"))))!;
  const n21 = (await writeTx((tx) => createCompetitionGroup(tx, group("N21"))))!;
  expect(await writeTx((tx) => createCompetitionGroup(tx, group("M21")))).toBeNull();
  expect(await writeTx((tx) => updateCompetitionGroup(tx, n21.id, group("M21")))).toBe("conflict");
  expect(await writeTx((tx) => updateCompetitionGroup(tx, m21.id, group("M21", 1500)))).toBe("ok");
  expect((await listCompetitionGroups(db)).map((row) => [row.name, row.priceCents])).toEqual([
    ["M21", 1500],
    ["N21", 1200],
  ]);

  expect(await writeTx((tx) => deleteCompetitionGroup(tx, m21.id))).toBe(true);
  expect(await writeTx((tx) => deleteCompetitionGroup(tx, m21.id))).toBe(false);
  expect(await writeTx((tx) => updateCompetitionGroup(tx, m21.id, group("M21")))).toBe("not_found");
  // a deleted group frees its name
  expect(await writeTx((tx) => updateCompetitionGroup(tx, n21.id, group("M21")))).toBe("ok");
  expect((await listCompetitionGroups(db)).map((row) => row.name)).toEqual(["M21"]);
});
