import { randomUUID } from "node:crypto";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { NextRequest } from "next/server";
import { auth } from "@/auth";
import { bootstrapAdminUser } from "@/lib/admin-user";
import { db, isUuid, writeTx } from "@/lib/db";
import { adminUsers, devices, events, paymentGroups, registrations, vouchers } from "@/lib/db/schema";
import { centsToEuros, eurosToCents, formatCents, optionalEurosToCents } from "@/lib/money";
import { verifyPassword } from "@/lib/password";
import { adminRoute } from "@/lib/session";
import { voucherUsage } from "@/lib/vouchers";
import { resetData } from "./harness";

beforeEach(resetData);
afterEach(() => {
  vi.unstubAllEnvs();
  vi.restoreAllMocks();
});

it("converts euros to cents and back", () => {
  expect(eurosToCents(12.5)).toBe(1250);
  expect(eurosToCents("12.50")).toBe(1250);
  expect(eurosToCents(0.29)).toBe(29);
  expect(eurosToCents(1.15)).toBe(115);
  expect(eurosToCents(0)).toBe(0);
  for (const bad of [-1, 1.005, "abc", "", null, undefined, Number.NaN, Number.POSITIVE_INFINITY]) {
    expect(eurosToCents(bad)).toBe("invalid");
  }
  expect(optionalEurosToCents("")).toBeNull();
  expect(optionalEurosToCents(null)).toBeNull();
  expect(optionalEurosToCents("6.5")).toBe(650);
  expect(optionalEurosToCents("x")).toBe("invalid");
  expect(centsToEuros(650)).toBe(6.5);
  expect(formatCents(1250)).toBe("€12.50");
  expect(formatCents(5)).toBe("€0.05");
  expect(formatCents(null)).toBe("-");
});

it("recognises a uuid", () => {
  expect(isUuid(randomUUID())).toBe(true);
  expect(isUuid("admin-default")).toBe(false);
  expect(isUuid(`${randomUUID()}'; drop table devices; --`)).toBe(false);
});

it("adminRoute answers 401 without a session and passes the admin and the params on with one", async () => {
  const handler = vi.fn(async (_request: NextRequest, context: { params: { id: string }; adminId: string }) =>
    Response.json(context),
  );
  const route = adminRoute(handler);
  const call = () => route(new NextRequest("http://portal/api/admin/x"), { params: Promise.resolve({ id: "7" }) });

  expect((await call()).status).toBe(401);
  expect(handler).not.toHaveBeenCalled();

  vi.mocked(auth).mockResolvedValueOnce({ user: { id: "admin-1" }, expires: "" } as never);
  const response = await call();
  expect(response.status).toBe(200);
  expect(await response.json()).toEqual({ params: { id: "7" }, adminId: "admin-1" });
});

it("creates the first admin from the environment and never touches an existing one", async () => {
  vi.stubEnv("PORTAL_DEFAULT_ADMIN_USERNAME", "ergo");
  vi.stubEnv("PORTAL_DEFAULT_ADMIN_PASSWORD", "correct horse");
  await bootstrapAdminUser(db);
  const [admin] = await db.select().from(adminUsers);
  expect(admin.username).toBe("ergo");
  expect(verifyPassword("correct horse", admin.passwordSalt, admin.passwordHash)).toBe(true);

  vi.stubEnv("PORTAL_DEFAULT_ADMIN_PASSWORD", "something else");
  await bootstrapAdminUser(db);
  expect(await db.select().from(adminUsers)).toEqual([admin]);
});

it("generates the first admin's password when none is configured, and shows it once", async () => {
  vi.stubEnv("PORTAL_DEFAULT_ADMIN_USERNAME", "");
  vi.stubEnv("PORTAL_DEFAULT_ADMIN_PASSWORD", "");
  const log = vi.spyOn(console, "log").mockImplementation(() => {});
  await bootstrapAdminUser(db);

  const [admin] = await db.select().from(adminUsers);
  expect(admin.username).toBe("admin");
  expect(verifyPassword("admin123", admin.passwordSalt, admin.passwordHash)).toBe(false);
  const password = /password (\S+)/.exec(String(log.mock.calls[0][0]))![1];
  expect(password.length).toBeGreaterThanOrEqual(16);
  expect(verifyPassword(password, admin.passwordSalt, admin.passwordHash)).toBe(true);
});

it("counts a voucher as used while a registration that is not cancelled names it", async () => {
  const { group, other, event, used, free, removed, twice } = await writeTx(async (tx) => {
    const [device] = await tx.insert(devices).values({ name: "Tahvel 1" }).returning();
    const [group, other] = await tx
      .insert(paymentGroups)
      .values([
        { name: "Kool nr 7", usesVouchers: true },
        { name: "Stebby", usesVouchers: true },
      ])
      .returning();
    const [event, later] = await tx
      .insert(events)
      .values([
        { name: "Neljapäevak 50", eventDate: "2026-12-12" },
        { name: "Neljapäevak 51", eventDate: "2026-12-19" },
      ])
      .returning();
    const give = (paymentGroupId: string, eolCode: string, extra = {}) =>
      tx.insert(vouchers).values({ paymentGroupId, eolCode, ...extra }).returning().then((rows) => rows[0]);
    const used = await give(group.id, "100", { note: "kevad" });
    const free = await give(group.id, "100");
    const removed = await give(group.id, "100", { deletedAt: new Date() });
    const freed = await give(group.id, "101");
    const twice = await give(other.id, "100");

    const register = (eventId: string, eolCode: string, voucherId: string, cancelledAt: Date | null = null) =>
      tx.insert(registrations).values({
        eventId,
        eolCode,
        competitionGroupId: randomUUID(),
        priceCents: 1000,
        paidCents: 0,
        paymentMethod: "other",
        voucherId,
        deviceId: device.id,
        registeredAt: new Date(),
        changedAt: new Date(),
        cancelledAt,
        lastDeviceEventPosition: 1,
      });
    await register(event.id, "100", used.id);
    // cancelling frees the voucher
    await register(event.id, "101", freed.id, new Date());
    // one voucher named by two registrations: both are shown
    await register(later.id, "100", twice.id);
    await register(later.id, "102", twice.id);
    return { group, other, event, used, free, removed, twice };
  });

  const usage = await voucherUsage(db, { paymentGroupId: group.id });
  expect(usage.map((holder) => [holder.eolCode, holder.left, holder.used])).toEqual([
    ["100", 1, 1],
    ["101", 1, 0],
  ]);
  const mine = usage[0].vouchers;
  expect(mine.map((voucher) => voucher.id).sort()).toEqual([used.id, free.id].sort());
  expect(mine.map((voucher) => voucher.id)).not.toContain(removed.id);
  expect(mine.find((voucher) => voucher.id === used.id)).toMatchObject({
    note: "kevad",
    usedBy: [{ eventId: event.id, eventName: "Neljapäevak 50", eventDate: "2026-12-12" }],
  });
  expect(mine.find((voucher) => voucher.id === free.id)!.usedBy).toEqual([]);

  const [stebby] = await voucherUsage(db, { paymentGroupId: other.id, eolCode: "100" });
  expect(stebby).toMatchObject({ left: 0, used: 1 });
  expect(stebby.vouchers).toMatchObject([{ id: twice.id, usedBy: [{ eventName: "Neljapäevak 51" }, { eventName: "Neljapäevak 51" }] }]);

  expect((await voucherUsage(db, { eolCode: "100" })).map((holder) => holder.paymentGroupId).sort()).toEqual(
    [group.id, other.id].sort(),
  );
  expect(await voucherUsage(db)).toHaveLength(3);
});
