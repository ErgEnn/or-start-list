export async function register() {
  if (process.env.NEXT_RUNTIME === "nodejs") {
    if (process.env.NODE_ENV === "production" && !process.env.DATABASE_URL) {
      console.error("FATAL: DATABASE_URL is not set.");
      process.exit(1);
    }
    const { migrate } = await import("drizzle-orm/node-postgres/migrator");
    const { connection } = await import("@/lib/db/connection");
    const { bootstrapAdminUser } = await import("@/lib/admin-user");
    const { archiveOldPortal, adoptOldAdmins } = await import("@/lib/old-portal");
    try {
      const archived = await archiveOldPortal(connection);
      // The only way the schema ever changes: every pending migration in drizzle/, at every start.
      await migrate(connection, { migrationsFolder: process.env.MIGRATIONS_DIR ?? `${process.cwd()}/drizzle` });
      if (archived) {
        await adoptOldAdmins(connection);
        console.log("The previous version's tables were set aside, unchanged, in the schema old_portal. Its admin users were kept.");
      }
      await bootstrapAdminUser(connection);
      console.log("Database migrations applied.");
    } catch (error) {
      console.error("FATAL: Failed to migrate the database:", error);
      process.exit(1);
    }

    try {
      const { startSourceCompetitorImports } = await import("@/lib/source-competitor-scheduler");
      startSourceCompetitorImports();
    } catch (error) {
      console.error("Failed to start the competitor imports; manual imports remain available:", error);
    }
  }
}
