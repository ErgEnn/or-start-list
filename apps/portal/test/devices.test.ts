import { eq } from "drizzle-orm";
import { beforeEach, expect, it } from "vitest";
import { db } from "@/lib/db";
import { adminUsers, auditLog, devices } from "@/lib/db/schema";
import { authenticateDevice, createDevice, issuePairingCode, listDevices, pairDevice, revokeDevice } from "@/lib/devices";
import { pairResponseSchema } from "@/lib/sync/protocol";
import { resetData } from "./harness";

const app = { version: "2.0.0", os: "windows" };
let adminId: string;

beforeEach(async () => {
  await resetData();
  [{ id: adminId }] = await db
    .insert(adminUsers)
    .values({ username: "admin", passwordHash: "x", passwordSalt: "x", displayName: "Admin" })
    .returning();
});

const bearer = (token: string) => `Bearer ${token}`;
const row = (id: string) => db.select().from(devices).where(eq(devices.id, id)).then((rows) => rows[0]);

it("creates a device with a one-time code and keeps no secret readable", async () => {
  const created = (await createDevice(db, "Tahvel 1", adminId))!;
  expect(created.pairingCode).toMatch(/^[0-9ABCDEFGHJKMNPQRSTVWXYZ]{8}$/);
  expect(created.pairingExpiresAt.getTime() - Date.now()).toBeGreaterThan(14 * 60 * 1000);
  expect(created.pairingExpiresAt.getTime() - Date.now()).toBeLessThanOrEqual(15 * 60 * 1000);
  expect(await createDevice(db, "Tahvel 1", adminId)).toBeNull();

  const paired = (await pairDevice(db, created.pairingCode, app))!;
  expect(pairResponseSchema.parse(paired)).toEqual(paired);
  expect(paired).toMatchObject({ deviceId: created.device.id, deviceName: "Tahvel 1" });

  // neither the code nor the token is anywhere in the database, the list or the audit log
  const everything = JSON.stringify([await db.select().from(devices), await listDevices(db), await db.select().from(auditLog)]);
  expect(everything).not.toContain(created.pairingCode);
  expect(everything).not.toContain(paired.token);
  expect(Object.keys((await listDevices(db))[0]).filter((key) => /hash|token|code/i.test(key))).toEqual([]);
  expect((await db.select().from(auditLog)).map((entry) => entry.action)).toEqual(["device_created"]);
});

it("accepts a pairing code once", async () => {
  const { pairingCode, device } = (await createDevice(db, "Tahvel 1", adminId))!;
  expect(await pairDevice(db, "00000000", app)).toBeNull();
  expect((await row(device.id)).status).toBe("pending");

  expect(await pairDevice(db, pairingCode, app)).not.toBeNull();
  expect(await row(device.id)).toMatchObject({ status: "active", appVersion: "2.0.0", platform: "windows", pairingCodeHash: null });
  expect(await pairDevice(db, pairingCode, app)).toBeNull();
});

it("refuses an expired pairing code", async () => {
  const { pairingCode, device } = (await createDevice(db, "Tahvel 1", adminId))!;
  await db.update(devices).set({ pairingExpiresAt: new Date(Date.now() - 1000) }).where(eq(devices.id, device.id));
  expect(await pairDevice(db, pairingCode, app)).toBeNull();
  expect((await row(device.id)).status).toBe("pending");
});

it("authenticates the token, and only the token", async () => {
  const { pairingCode, device } = (await createDevice(db, "Tahvel 1", adminId))!;
  const { token } = (await pairDevice(db, pairingCode, app))!;

  expect(await authenticateDevice(db, bearer(token))).toEqual({ id: device.id, name: "Tahvel 1" });
  expect((await row(device.id)).lastSeenAt).not.toBeNull();

  expect(await authenticateDevice(db, null)).toBeNull();
  expect(await authenticateDevice(db, token)).toBeNull();
  expect(await authenticateDevice(db, bearer(`${token.slice(0, -1)}${token.endsWith("A") ? "B" : "A"}`))).toBeNull();
  expect(await authenticateDevice(db, bearer(pairingCode))).toBeNull();
});

it("pairing again replaces the token; the old one works until then", async () => {
  const { pairingCode, device } = (await createDevice(db, "Tahvel 1", adminId))!;
  const first = (await pairDevice(db, pairingCode, app))!;

  const again = (await issuePairingCode(db, device.id, adminId))!;
  expect(again.pairingCode).not.toBe(pairingCode);
  expect(await authenticateDevice(db, bearer(first.token))).not.toBeNull();

  const second = (await pairDevice(db, again.pairingCode, app))!;
  expect(second.deviceId).toBe(device.id);
  expect(await authenticateDevice(db, bearer(first.token))).toBeNull();
  expect(await authenticateDevice(db, bearer(second.token))).not.toBeNull();
});

it("revoking ends access at once, until the device is paired again", async () => {
  const { pairingCode, device } = (await createDevice(db, "Tahvel 1", adminId))!;
  const { token } = (await pairDevice(db, pairingCode, app))!;
  const pendingCode = (await issuePairingCode(db, device.id, adminId))!;

  expect(await revokeDevice(db, device.id, adminId)).toBe(true);
  expect(await authenticateDevice(db, bearer(token))).toBeNull();
  // a code issued before the revoke dies with it
  expect(await pairDevice(db, pendingCode.pairingCode, app)).toBeNull();
  expect((await row(device.id)).status).toBe("revoked");

  const fresh = (await issuePairingCode(db, device.id, adminId))!;
  const paired = (await pairDevice(db, fresh.pairingCode, app))!;
  expect(await authenticateDevice(db, bearer(paired.token))).not.toBeNull();
  expect(await authenticateDevice(db, bearer(token))).toBeNull();

  const unknown = "3f0c7a52-9d1e-4c1b-8a57-2f6f0f3f9a10";
  expect(await revokeDevice(db, unknown, adminId)).toBe(false);
  expect(await issuePairingCode(db, unknown, adminId)).toBeNull();
});
