import { drizzle } from "drizzle-orm/node-postgres";
import { Pool } from "pg";

// The docker-compose database, for development only. Production names its own: instrumentation.ts
// refuses to start without DATABASE_URL (the check is not here because `next build` loads this file).
const developmentUrl =
  process.env.NODE_ENV === "production" ? undefined : "postgresql://or_user:or_password@localhost:5432/or_start_list";

// Kept apart from lib/db.ts so that the tests can replace it with their own database (test/setup.ts).
export const connection = drizzle(new Pool({ connectionString: process.env.DATABASE_URL ?? developmentUrl }));
