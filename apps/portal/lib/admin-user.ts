import { randomBytes } from "node:crypto";
import type { Db } from "@/lib/db";
import { adminUsers } from "@/lib/db/schema";
import { hashPassword } from "@/lib/password";

/** Start-up only: creates the first admin when there is none. Never changes an existing user. */
export async function bootstrapAdminUser(db: Db) {
  const [existing] = await db.select({ id: adminUsers.id }).from(adminUsers).limit(1);
  if (existing) {
    return;
  }

  const username = process.env.PORTAL_DEFAULT_ADMIN_USERNAME || "admin";
  const configured = process.env.PORTAL_DEFAULT_ADMIN_PASSWORD;
  const password = configured || randomBytes(12).toString("base64url");
  const { hash, salt } = hashPassword(password);
  await db.insert(adminUsers).values({
    username,
    passwordHash: hash,
    passwordSalt: salt,
    displayName: process.env.PORTAL_DEFAULT_ADMIN_DISPLAY_NAME || "Administrator",
  });

  if (!configured) {
    console.log(`Created admin user "${username}" with password ${password} (shown only this once).`);
  }
}
