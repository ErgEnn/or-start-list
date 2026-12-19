import { createHash, randomBytes } from "node:crypto";
import { and, asc, desc, eq, gt, inArray } from "drizzle-orm";
import type { Db } from "@/lib/db";
import { auditLog, deviceEvents, devices } from "@/lib/db/schema";
import type { PairResponse } from "@/lib/sync/protocol";

// protocol.md 3
const PAIRING_ALPHABET = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const PAIRING_TTL_MS = 15 * 60 * 1000;

const sha256 = (value: string) => createHash("sha256").update(value).digest("hex");

// Secrets are returned once and stored only as their hash.
function newPairingCode() {
  // 256 is a multiple of 32, so the modulo keeps every character equally likely
  const pairingCode = Array.from(randomBytes(8), (byte) => PAIRING_ALPHABET[byte % 32]).join("");
  const pairingExpiresAt = new Date(Date.now() + PAIRING_TTL_MS);
  return { pairingCode, pairingExpiresAt, stored: { pairingCodeHash: sha256(pairingCode), pairingExpiresAt } };
}

const audit = (db: Db, adminId: string, action: string, payload: Record<string, unknown>) =>
  db.insert(auditLog).values({ actorType: "admin_user", actorId: adminId, action, payload });

/** Returns null when the name is taken. */
export function createDevice(db: Db, name: string, adminId: string) {
  return db.transaction(async (tx) => {
    const { stored, ...code } = newPairingCode();
    const [device] = await tx
      .insert(devices)
      .values({ name, createdBy: adminId, ...stored })
      .onConflictDoNothing({ target: devices.name })
      .returning({ id: devices.id, name: devices.name });
    if (!device) {
      return null;
    }
    await audit(tx, adminId, "device_created", { deviceId: device.id, name });
    return { device, ...code };
  });
}

/**
 * A new pairing code for an existing device: to pair it again, or after a revoke. The current
 * token keeps working until the new code is used. Returns null when there is no such device.
 */
export function issuePairingCode(db: Db, deviceId: string, adminId: string) {
  return db.transaction(async (tx) => {
    const { stored, ...code } = newPairingCode();
    const updated = await tx.update(devices).set(stored).where(eq(devices.id, deviceId)).returning({ id: devices.id });
    if (updated.length === 0) {
      return null;
    }
    await audit(tx, adminId, "device_pairing_code_issued", { deviceId });
    return code;
  });
}

/** Ends the device's access at once. Returns false when there is no such device. */
export function revokeDevice(db: Db, deviceId: string, adminId: string) {
  return db.transaction(async (tx) => {
    const updated = await tx
      .update(devices)
      .set({ status: "revoked", tokenHash: null, pairingCodeHash: null, pairingExpiresAt: null })
      .where(eq(devices.id, deviceId))
      .returning({ id: devices.id });
    if (updated.length === 0) {
      return false;
    }
    await audit(tx, adminId, "device_revoked", { deviceId });
    return true;
  });
}

/** For the admin page. Selects no hash. */
export function listDevices(db: Db) {
  return db
    .select({
      id: devices.id,
      name: devices.name,
      status: devices.status,
      pairingExpiresAt: devices.pairingExpiresAt,
      pairedAt: devices.pairedAt,
      lastSeenAt: devices.lastSeenAt,
      appVersion: devices.appVersion,
      platform: devices.platform,
      pendingCount: devices.pendingCount,
      lastError: devices.lastError,
    })
    .from(devices)
    .orderBy(asc(devices.name));
}

/** "Sync problems": the newest events that were stored but could not be applied (failed), or had nothing to apply to (skipped). */
export function listSyncProblems(db: Db) {
  return db
    .select({
      position: deviceEvents.position,
      receivedAt: deviceEvents.receivedAt,
      deviceName: devices.name,
      type: deviceEvents.type,
      status: deviceEvents.applyStatus,
      note: deviceEvents.applyNote,
      payload: deviceEvents.payload,
    })
    .from(deviceEvents)
    .innerJoin(devices, eq(devices.id, deviceEvents.deviceId))
    .where(inArray(deviceEvents.applyStatus, ["failed", "skipped"]))
    .orderBy(desc(deviceEvents.position))
    .limit(200);
}

/**
 * Exchanges a pairing code for a token. One statement, so a code works once even when two
 * requests race. Null for a wrong, used or expired code; the caller must not say which.
 */
export async function pairDevice(db: Db, code: string, app: { version: string; os: string }): Promise<PairResponse | null> {
  const token = `ord_${randomBytes(32).toString("base64url")}`;
  const [device] = await db
    .update(devices)
    .set({
      status: "active",
      tokenHash: sha256(token),
      pairedAt: new Date(),
      pairingCodeHash: null,
      pairingExpiresAt: null,
      appVersion: app.version,
      platform: app.os,
    })
    .where(and(eq(devices.pairingCodeHash, sha256(code)), gt(devices.pairingExpiresAt, new Date())))
    .returning({ id: devices.id, name: devices.name });
  return device ? { deviceId: device.id, deviceName: device.name, token } : null;
}

/** The device behind an `Authorization: Bearer <token>` header, or null. Also records that it was seen. */
export async function authenticateDevice(db: Db, authorization: string | null) {
  const token = /^Bearer (ord_[A-Za-z0-9_-]{43})$/.exec(authorization ?? "")?.[1];
  if (!token) {
    return null;
  }
  const [device] = await db
    .update(devices)
    .set({ lastSeenAt: new Date() })
    .where(and(eq(devices.tokenHash, sha256(token)), eq(devices.status, "active")))
    .returning({ id: devices.id, name: devices.name });
  return device ?? null;
}
