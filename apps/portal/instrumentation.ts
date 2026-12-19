export async function register() {
  if (process.env.NEXT_RUNTIME === "nodejs") {
    const { migrate } = await import("drizzle-orm/node-postgres/migrator");
    const { connection } = await import("@/lib/db/connection");
    const { bootstrapAdminUser } = await import("@/lib/admin-user");
    try {
      // The only way the schema ever changes: every pending migration in drizzle/, at every start.
      await migrate(connection, { migrationsFolder: process.env.MIGRATIONS_DIR ?? `${process.cwd()}/drizzle` });
      await bootstrapAdminUser(connection);
      console.log("Database migrations applied.");
    } catch (error) {
      console.error("FATAL: Failed to migrate the database:", error);
      process.exit(1);
    }

    try {
      const { startSourceCompetitorImportScheduler } = await import("@/lib/source-competitor-scheduler");
      await startSourceCompetitorImportScheduler();
    } catch (error) {
      console.error("Failed to start source competitor scheduler; manual imports remain available:", error);
    }

    try {
      const { startSourceCompetitorCsvPoller } = await import("@/lib/source-competitor-poller");
      startSourceCompetitorCsvPoller();
    } catch (error) {
      console.error("Failed to start CSV competitor poller:", error);
    }
  }
}
