import { drizzle } from "drizzle-orm/node-postgres";
import { Pool } from "pg";

// Kept apart from lib/db.ts so that the tests can replace it with their own database (test/setup.ts).
export const connection = drizzle(
  new Pool({
    connectionString: process.env.DATABASE_URL ?? "postgresql://or_user:or_password@localhost:5432/or_start_list",
  }),
);
