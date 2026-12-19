# OR Start List

Offline-first registration for orienteering events.

- `apps/tablet`: the registration app for a Windows touch tablet (native Rust, egui).
- `apps/portal`: the management portal (Next.js, PostgreSQL).
- `crates/`: the tablet's building blocks: rules and model (`or-core`), local storage (`or-store`), sync (`or-sync`), SportIdent reader (`or-si`).
- `protocol/fixtures`: example sync messages, tested from both sides.

The tablet works with no connection at all: every registration is saved locally first and uploaded whenever the portal is reachable.

## Documents

- `docs/rewrite/design.md`: what was built and why
- `docs/rewrite/protocol.md`: the tablet ↔ portal sync contract
- `docs/rewrite/portal-notes.md`: rules for changing the portal's data layer
- `docs/rewrite-brief/`: the old system's features and problems, and the goals of the rewrite

`docs/APP_DESCRIPTION.md` and `docs/IMPLEMENTATION_NOTES.md` describe the old system.

## Tablet app

Needs Rust 1.95 or newer.

```
cargo run -p or-tablet
cargo test --workspace
```

The Windows exe is built by GitHub Actions (`.github/workflows/tablet-build.yml`) and attached to a release. It is a single unsigned file: copy it to the tablet and run it.

First start: enter the portal's address and the pairing code shown on the portal's Devices page.

## Portal

Needs Node.js 20+ and pnpm.

```
pnpm install
docker compose up -d      # PostgreSQL
pnpm dev:portal
pnpm test
```

- Settings go in `apps/portal/.env` (template: `apps/portal/.env.example`).
- The database schema is `apps/portal/lib/db/schema.ts`. Migrations are in `apps/portal/drizzle/` and are **applied automatically when the portal starts**. After changing the schema run `pnpm --filter @or/portal db:generate` and commit the new migration.
- Upgrading from the old version needs no manual step: at its first start the portal moves the old tables, unchanged, into the schema `old_portal` and keeps the admin users (`docs/rewrite/design.md` section 4). Back up the database first.
- The first admin user is created at start-up when none exists, from `PORTAL_DEFAULT_ADMIN_USERNAME` and `PORTAL_DEFAULT_ADMIN_PASSWORD`. Without a password variable a random one is printed once in the log.
