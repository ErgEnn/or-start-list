import { eq } from "drizzle-orm";
import type { Db } from "@/lib/db";
import { adminUsers } from "@/lib/db/schema";
import { hashPassword, verifyPassword } from "@/lib/password";

// Failed sign-ins per username and per address, in memory: enough to stop guessing at a password.
// shortcut: per process and forgotten at restart; keep the counts in the database if the portal ever runs as several containers
const MAX_FAILURES = 10;
const WINDOW_MS = 5 * 60 * 1000;
const failures = new Map<string, { count: number; resetAt: number }>();

// An unknown username is checked against this, so it answers no faster than a known one.
const nobody = hashPassword("");

/**
 * The admin with this username and password, or null. "throttled" after too many failures for
 * the username or from the address: then not even the right password is looked at.
 */
export async function checkLogin(db: Db, username: string, password: string, address: string, now = Date.now()) {
  for (const [key, entry] of failures) {
    if (entry.resetAt <= now) {
      failures.delete(key);
    }
  }
  const keys = [`username ${username}`, `address ${address}`];
  if (keys.some((key) => (failures.get(key)?.count ?? 0) >= MAX_FAILURES)) {
    return "throttled";
  }

  const [admin] = await db.select().from(adminUsers).where(eq(adminUsers.username, username)).limit(1);
  const matches = verifyPassword(password, admin?.passwordSalt ?? nobody.salt, admin?.passwordHash ?? nobody.hash);
  if (admin && matches) {
    return admin;
  }
  for (const key of keys) {
    const entry = failures.get(key) ?? { count: 0, resetAt: now + WINDOW_MS };
    entry.count += 1;
    failures.set(key, entry);
  }
  return null;
}
