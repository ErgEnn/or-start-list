# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project Overview

OR Start List is an offline-first registration platform for orienteering competitions. Staff register competitors on a Windows touch tablet at events without internet connectivity; the tablet syncs with a web portal whenever a connection is available.

This is the from-scratch rewrite. The design and the reasons behind it are in `docs/rewrite/`:

- `design.md` — what was decided and why
- `protocol.md` — the tablet ↔ portal sync contract
- `portal-notes.md` — rules for changing the portal's data layer
- `research/` — the eight design reports the decisions came from

## Structure

- **apps/tablet** — the tablet app: native Rust, egui/eframe (version pinned). Package `or-tablet`.
- **apps/portal** — Next.js 15 management portal (PostgreSQL via Drizzle ORM, NextAuth, Ant Design)
- **crates/or-core** — pure business rules and the in-memory model. No disk, network, clock or threads.
- **crates/or-store** — SQLite: append-only event log, mirrored portal data, the store thread, journal file
- **crates/or-sync** — sync protocol client and the sync thread
- **crates/or-si** — SPORTident Reader BT over Bluetooth LE: message decoder and reader thread
- **protocol/fixtures** — example protocol messages, parsed by both the Rust and the portal tests

Cargo workspace at the repo root. pnpm workspace contains only `apps/portal`.

## Common Commands

```bash
# Tablet app
cargo run -p or-tablet                  # run the app (data in the OS local-data dir, or-start-list/)
cargo run -p or-tablet -- --gallery     # widget gallery with fake data
cargo test --workspace                  # all Rust tests (UI tests render off-screen, need Vulkan)
cargo clippy --workspace --all-targets

# Portal
docker compose up -d                    # PostgreSQL for local development
pnpm dev:portal                         # dev server; applies migrations at start
pnpm test                               # portal tests (in-process PostgreSQL, no server needed)
pnpm typecheck
pnpm --filter @or/portal db:generate    # generate a migration after editing lib/db/schema.ts

# Real tablet sync client against the real portal handlers
cd apps/portal && OR_E2E=1 pnpm test e2e

# The app's own screens against a running portal (see the file's header)
OR_E2E_URL=… OR_E2E_PAIRING_CODE=… cargo test -p or-tablet --test portal_e2e -- --ignored
```

## Architecture

### Tablet

Four threads: UI (owns the in-memory model, never touches disk or network), store (the only SQLite writer), sync (HTTP, always with timeouts), SI (Bluetooth LE). They talk through channels.

A save: the core validates and prices the draft → the store thread appends the events to the log and applies them in one SQLite transaction (`synchronous=FULL`), then appends them to `journal.jsonl` → only then the UI shows "saved" → the sync thread uploads when the portal is reachable.

### Sync (event log up, revisions down)

- **Up:** `POST /api/sync/v1/events` sends the unacknowledged tail of the tablet's append-only event log. Events carry full state; the portal stores them per stream, applies them in arrival order and never rejects one for what it says.
- **Down:** `GET /api/sync/v1/changes?lane=…&since=…` returns rows with `rev > since`. Every downloaded table has a `rev` column filled by a database trigger from one sequence. Three lanes: `core`, `registrations`, `directory`.
- **Pairing:** `POST /api/sync/v1/pair` exchanges a one-time code for a device token (stored hashed).

### Portal

Schema in `apps/portal/lib/db/schema.ts`; SQL migrations in `apps/portal/drizzle/`, applied automatically at start-up (`instrumentation.ts`). Admin API under `app/api/admin/` (wrap handlers in `adminRoute`), dashboard pages under `app/dashboard/`, public `/live` count page.

## Key Conventions

- **Business rules live once, in `or-core`** (eligibility, pricing, vouchers, lists, search). The GUI renders the `Draft`/`Model`; the portal never recomputes a price.
- **The UI thread does no I/O.** Anything touching disk or network goes through the store or sync thread.
- **The tablet's event log is append-only** and never pruned. Everything else on the tablet can be rebuilt.
- **Portal migrations are applied automatically at start-up. Never require a manual migration step.** Schema changes are new migration files; never edit an existing one. This is a production app.
- **Portal writes to downloaded tables go through `writeTx`**; never `DELETE` from them (soft delete); never write `rev`. See `docs/rewrite/portal-notes.md`.
- **A protocol change is a change to `docs/rewrite/protocol.md` and `protocol/fixtures/` first**, then both sides.
- Money is integer cents everywhere.
- All tablet UI text goes through `apps/tablet/src/strings.rs` (Estonian). Portal text is in Estonian and English.
- A shortcut with a known limit is marked `// shortcut: <limit>, <when to upgrade>`.

## Environment

### Portal
- `DATABASE_URL` — PostgreSQL connection
- `AUTH_SECRET` — session signing key
- `PORTAL_DEFAULT_ADMIN_USERNAME` / `PORTAL_DEFAULT_ADMIN_PASSWORD` — first admin, created only when no admin exists
- `COMPETITOR_SOURCE_URL`, `COMPETITOR_CSV_SOURCE_URL` — the federation register downloads

### Tablet
- Settings (portal URL, device token, text scale, selected event) live in the local SQLite database
- Data directory: `{local app data}/or-start-list/` (`tablet.sqlite`, `journal.jsonl`, `backup/`, `log/app.log`, `app.lock`)
