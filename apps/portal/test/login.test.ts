import { beforeAll, expect, it, vi } from "vitest";
import { db } from "@/lib/db";
import { adminUsers } from "@/lib/db/schema";
import { checkLogin } from "@/lib/login";
import { hashPassword, verifyPassword } from "@/lib/password";
import { resetData } from "./harness";

// the real functions, counted
vi.mock("@/lib/password", { spy: true });

// The failure counts live in memory for the whole file: every test uses its own names and addresses.
beforeAll(async () => {
  await resetData();
  const users = ["anu", "tiit", "mari"].map((username) => {
    const { hash, salt } = hashPassword("õige parool");
    return { username, passwordHash: hash, passwordSalt: salt, displayName: username };
  });
  await db.insert(adminUsers).values(users);
});

it("signs in with the right password only", async () => {
  expect(await checkLogin(db, "anu", "õige parool", "10.0.0.1")).toMatchObject({ username: "anu", displayName: "anu" });
  expect(await checkLogin(db, "anu", "vale parool", "10.0.0.1")).toBeNull();
  expect(await checkLogin(db, "ANU", "õige parool", "10.0.0.1")).toBeNull();
});

it("spends as long on a username nobody has", async () => {
  vi.mocked(verifyPassword).mockClear();
  expect(await checkLogin(db, "nobody", "õige parool", "10.0.0.2")).toBeNull();
  expect(verifyPassword).toHaveBeenCalledTimes(1);
});

it("stops after ten failures for a username, wherever they come from", async () => {
  const start = Date.now();
  for (let attempt = 0; attempt < 10; attempt += 1) {
    expect(await checkLogin(db, "tiit", "arvan", `10.1.0.${attempt}`, start)).toBeNull();
  }
  // not even the right password, and from an address that never failed
  vi.mocked(verifyPassword).mockClear();
  expect(await checkLogin(db, "tiit", "õige parool", "10.1.1.1", start + 60_000)).toBe("throttled");
  expect(verifyPassword).not.toHaveBeenCalled();
  // others are not affected
  expect(await checkLogin(db, "anu", "õige parool", "10.1.1.1", start + 60_000)).toMatchObject({ username: "anu" });

  // five minutes after the first failure the count starts again
  expect(await checkLogin(db, "tiit", "õige parool", "10.1.1.1", start + 5 * 60_000)).toMatchObject({ username: "tiit" });
});

it("stops after ten failures from an address, whatever the username", async () => {
  const start = Date.now();
  for (let attempt = 0; attempt < 10; attempt += 1) {
    expect(await checkLogin(db, `proov${attempt}`, "arvan", "10.2.0.1", start)).toBeNull();
  }
  expect(await checkLogin(db, "mari", "õige parool", "10.2.0.1", start + 1)).toBe("throttled");
  expect(await checkLogin(db, "mari", "õige parool", "10.2.0.2", start + 1)).toMatchObject({ username: "mari" });
  expect(await checkLogin(db, "mari", "õige parool", "10.2.0.1", start + 5 * 60_000)).toMatchObject({ username: "mari" });
});
