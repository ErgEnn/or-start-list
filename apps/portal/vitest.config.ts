import { fileURLToPath } from "node:url";
import { defineConfig } from "vitest/config";

export default defineConfig({
  resolve: { alias: { "@": fileURLToPath(new URL(".", import.meta.url)).replace(/\/$/, "") } },
  test: {
    include: ["test/**/*.test.ts"],
    setupFiles: ["test/setup.ts"],
    // Each file gets its own in-memory database. A real PostgreSQL (TEST_DATABASE_URL) is one
    // database, emptied at the start of every file, so there the files run one after another.
    fileParallelism: !process.env.TEST_DATABASE_URL,
  },
});
