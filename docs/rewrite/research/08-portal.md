# 08 — Portal: change plan and data model

Scope: `apps/portal` (Next.js 15.5.12, Drizzle 0.44.7, NextAuth 5 beta, PostgreSQL 16). Everything below comes from reading the code on branch `rewrite`; bugs are read from code, not reproduced. One thing was executed: a PGlite feature check (section 9).

**In one paragraph.** Pages, look and framework stay. What changes underneath: a new schema (16 tables instead of 20, one definition instead of two), three device endpoints instead of nine, device pairing, real migrations at start-up, integer cents, soft deletes with a per-row revision for the downward feed, an append-only device event store with projections, and a corrections page. `packages/eol-import` and (if the tablet is not TypeScript) `packages/shared` are deleted.

---

## 1. Inventory with verdicts

### API routes

| Route | Verdict | Reason |
|---|---|---|
| `api/auth/[...nextauth]` | keep | login unchanged |
| `api/live` | change | count only non-cancelled registrations of a non-deleted event; return 503 on DB error (today it returns 200 with `count: 0`, so the finish-line page shows 0 when the database is down) |
| `api/sync/device-cycle` | delete | replaced by push + pull |
| `api/sync/heartbeat` | delete | status fields ride on the sync request; `last_seen_at` updated on any authenticated call |
| `api/sync/push`, `pull`, `competitors`, `events`, `payment-groups`, `map-preferences` | delete | no caller: `apps/desktop/src-tauri/src/sync.rs` only calls `device-cycle` and `heartbeat` |
| `api/sync/registrations/publish` | delete | no caller anywhere; only writer of `published_registrations` |
| `api/admin/import/eol` | delete | no page or client calls it; it is the only user of `@or/eol-import` and the only writer of `classes`, event-scoped `competitors`, `event_snapshot_versions` |
| `api/admin/rental-sis`, `rental-sis/[code]` | delete | only called from the unlinked rental page |
| `api/admin/competitors` (GET all) | change | becomes server-side search `?q=&limit=&offset=`; today it is a legacy fallback returning 50,000 rows |
| `api/admin/competitors/changes` | delete | fed the browser IndexedDB copy (see pages table) |
| `api/admin/competitors/import-source` | keep | status now read from `import_runs` |
| `api/admin/competition-groups`, `[name]` | change | key by id, not name; `priceCents`; soft delete |
| `api/admin/devices` | change | list all devices (today filtered to the logged-in admin); never return a key (today it reads the plaintext key back out of `audit_log`) |
| `api/admin/devices/provision` | change | creates device + one-time pairing code; add `devices/[id]/pairing-code` (re-pair) and `devices/[id]/revoke` |
| `api/admin/events`, `events/[eventId]` | change | uuid id; soft delete + restore; registrations read from the projection; cents |
| `api/admin/events/[eventId]/courses` | change | drop `classId: "manual"` and `priceCents: 0`; soft delete removed courses |
| `api/admin/info-pages`, `[id]` | change | store and validate Tiptap JSON (section 6) |
| `api/admin/map-preferences`, `[competitorId]`, `import` | change | key is `eol_code`; import diffs instead of delete-all + insert (which would resend every row to tablets) |
| `api/admin/payment-groups` + 5 sub-routes | change | cents; "compensation used" counted by `payment_group_id`, not by `other(<name>)` text; soft delete; member import diffs |
| `api/admin/reserved-codes`, `[code]` | change | drop the nine copied competitor columns; claimed state comes from the projection |
| **new** `api/device/pair` | add | pairing code → token |
| **new** `api/sync/push`, `api/sync/pull` | add | shapes belong to the protocol agent; portal provides `ingestEvents()` and `changesSince()` |
| **new** `api/admin/corrections`, `corrections/[id]` | add | list, dismiss |

### Pages

| Page | Verdict | Reason |
|---|---|---|
| `/` login, `/dashboard`, `/dashboard/events`, `events/[id]/basic`, `events/[id]/courses`, `competition-groups`, `payment-groups` (list, settings, members), `map-preferences` | keep | only the fetch shapes change (ids, cents converted at the form edge) |
| `/dashboard/competitors` | change | server-side search. Today `lib/hooks/use-competitor-search.ts` copies the whole directory into IndexedDB and re-downloads all of it whenever the server version moves. Its Fuse query uses `^term`, which is exact prefix matching, so a SQL prefix search loses nothing. Removes `fuse.js`, `idb`, about 320 lines. The same hook serves the member pickers on payment groups and map preferences |
| `events/[id]/competitors` | change | paying group from the FK; Excel sheet per *paying* group (today the sheets are by membership and keyed by group name, so same-named groups collide) |
| `reserved-codes` | change | columns: code, claimed at, device, competitor (joined) |
| `info-pages` | change | editor emits JSON; trim toolbar (section 6) |
| `devices` | change | pairing-code flow, revoke, app version, pending count |
| `rental-sis` | delete | not in the menu, not used by the app |
| **new** `/dashboard/corrections` | add | section 5 |
| `/live` | keep | show a "stale" marker when the API fails |

Schema objects dropped: `classes`, event-scoped `competitors`, `quick_filters`, `pricing_rules`, `event_snapshot_versions`, `published_registrations`, `rental_sis`, `courses.price_cents`, `courses.class_id`. Dead code: `authenticateDeviceByName` (no caller), `handleImageUpload` (demo stub).

---

## 2. Competitor import today

**Identity.** XML: `competitorId = PersonId`, then `eolNumber = competitorId` (`lib/source-competitors.ts:186`). CSV: both set to column 0. The two columns are always equal; the primary key is `competitor_id`, the upsert conflict target is the unique index on `eol_number`. Other tables reference `competitor_id` with no foreign key. One key is enough.

**Fields.** XML gives names, gender (`Sex`/`Gender` element or attribute; M/N/F), birth date (invalid dates such as `1993-00-00` dropped), club (`ShortName`, else `Name`, else `ClubId`), SI cards. CSV (`;`-separated: code, last, first, club, gender, dob, group) gives names, gender, dob; club is deliberately ignored. Rows without a first or last name are skipped. XML may arrive gzipped or as base64 `CompressedData` chunks; both are handled.

**SI cards.** All `CCardId` values de-duplicated and joined with commas into one text column.

**Versioning and hashing.** `version` is an integer; each run computes `max(version)+1` once and stamps every changed row with it. XML detects change by `payload_hash` (sha256 of 8 fields); CSV detects change by comparing four columns and does not update `payload_hash`. There is no index on `version`, so every device cycle sorts the table.

**Deletes.** None. `deletedCount: 0` is hard-coded; a person removed from the register stays forever.

**Cost per run.** Download, full parse, 50,000 hashes, two `max()` scans, about 50 `INSERT … ON CONFLICT` statements of 1,000 rows (12,000 bind parameters each) in one transaction. Unchanged rows are not rewritten but are still row-locked.

**Schedulers.** (a) `source-competitor-scheduler.ts`: XML daily at 16:00 Europe/Tallinn, with about 90 lines of hand-written time-zone arithmetic, plus a catch-up at start-up. (b) `source-competitor-poller.ts`: CSV every 5 minutes, only if a device heartbeat arrived in the last 10 minutes. Each import has its own in-process "already running" guard.

### Bugs and races found

1. **Lost competitor updates (race).** Both imports and the `reserved_code_claimed` handler compute `max(version)+1` without a lock. If the XML run (long) and a CSV run (short) overlap, both use version N+1; the CSV commits first, a tablet syncs and stores N+1, then the XML commits its rows also at N+1. The device cycle asks for `version > N+1` and never receives them. This is probably why the app needs a "Refresh competitors" button.
2. **Poison outbox item.** The device cycle is one transaction. A registration for a deleted event, or a member add for a deleted payment group, violates a foreign key, the whole request returns 500, and the tablet retries the same item forever.
3. **Silent loss after reinstall.** Registrations are de-duplicated on `(device_id, local_seq)`. A reinstalled tablet with the same key restarts at sequence 1; its new registrations collide with old rows, are dropped by `onConflictDoNothing`, and are acknowledged.
4. **Events with registrations cannot be deleted.** `registrations.event_id` is `ON DELETE RESTRICT`; the DELETE handler does not catch the error.
5. **Manual EOL code blanks a real person.** `reserved_code_claimed` with a typed code that already exists overwrites that person's names with empty strings until the next import restores them.
6. **Two hash schemes in one column** cause each CSV-detected change to be re-sent after the next XML run.
7. `getSourceCompetitorChanges` inside the device cycle uses the global `db`, not the transaction, so it cannot see rows written earlier in the same request.

### Keep

The parsers and normalisers (`parseSourceCompetitorsXml`, `parseSourceCompetitorsCsv`, `normalizeDob`, `normalizeGender`, the compression handling), 1,000-row batches with `ON CONFLICT … DO UPDATE … WHERE … IS DISTINCT FROM`, both sources, the manual button.

### Simplify

- One key: `eol_code text PRIMARY KEY`.
- Drop `payload_hash` and `version`; each source compares only the columns it owns; the trigger assigns `rev`.
- SI cards as `text[]`.
- Skip the run when `sha256(body)` equals the last run's (stored in `import_runs`). Most 5-minute CSV polls then touch nothing.
- One scheduler: a 60-second tick. CSV if a device was seen in the last 10 minutes and the last check is 5 minutes old; XML if it is past 16:00 in Tallinn (`Intl.DateTimeFormat`, as `api/live` already does) and no successful XML run exists for today, or none exists at all. Catch-up falls out of the first tick.
- XML run marks missing people as deleted, guarded: skip that step if the parsed count is below 90% of the live count.
- `AbortSignal.timeout(60_000)` on the downloads.

---

## 3. New PostgreSQL schema

Conventions: money is `integer` cents. Portal-created ids are `uuid DEFAULT gen_random_uuid()`. Tables marked **S** flow down to tablets and carry `updated_at timestamptz`, `deleted_at timestamptz`, `rev bigint NOT NULL DEFAULT 0` with `UNIQUE (rev)`. Two S tables express deletion differently: `registrations` uses `cancelled_at`, `competitor_corrections` uses `status`.

| Table | Columns (beyond the S columns) | Keys and indexes |
|---|---|---|
| `admin_users` | `id uuid`, `username`, `password_hash`, `password_salt`, `display_name`, `created_at` | PK id; unique username |
| `devices` | `id uuid`, `name`, `status` (`pending`/`active`/`revoked`), `pairing_code_hash`, `pairing_expires_at`, `token_hash`, `paired_at`, `created_by → admin_users`, `created_at`, `last_seen_at`, `app_version`, `platform`, `last_error`, `pending_count int` | PK id; unique name; unique token_hash |
| `competitors` **S** | `eol_code text`, `first_name`, `last_name` (default `''`), `gender` (official), `birth_date date` (official), `club`, `si_cards text[]`, `source_first_seen_at` (null = added at the desk, not yet in the register) | PK eol_code; (last_name, first_name) |
| `competitor_corrections` **S** | `id uuid`, `eol_code`, `field` (`gender`/`birth_date`), `value text` (`male`/`female`, or `YYYY` or `YYYY-MM-DD`), `source_value_before text`, `status` (`open`/`resolved`/`dismissed`), `corrected_at` (tablet clock), `device_id`, `device_event_id`, `resolved_at`, `resolved_by` | PK id; unique (eol_code, field); partial index on status = 'open' |
| `events` **S** | `id uuid`, `name`, `event_date date NOT NULL`, `created_at` | PK id; (event_date) |
| `courses` **S** | `id uuid`, `event_id → events`, `name`, `length_m int`, `points int` | PK id; (event_id) |
| `competition_groups` **S** | `id uuid`, `name`, `gender`, `min_birth_year`, `max_birth_year`, `price_cents int` | PK id; unique (name) where deleted_at is null |
| `payment_groups` **S** | `id uuid`, `name`, `color_hex`, `price_override_cents int`, `auto_from_registrations bool`, `sort_order int` | PK id |
| `payment_group_members` **S** | `payment_group_id → payment_groups`, `eol_code`, `price_override_cents int`, `compensation_limit int` | PK (payment_group_id, eol_code); (eol_code) |
| `map_preferences` **S** | `eol_code`, `course_name`, `waterproof_map bool` | PK eol_code |
| `reserved_codes` **S** | `code text`, `claimed_at`, `claimed_by_device`, `created_at` | PK code |
| `info_pages` **S** | `id uuid`, `title`, `doc jsonb` | PK id |
| `device_events` | below | |
| `registrations` **S** | below | |
| `import_runs` | `id identity`, `source` (`xml`/`csv`), `trigger`, `started_at`, `finished_at`, `status` (`ok`/`unchanged`/`failed`), `body_sha256`, `row_count`, `changed_count`, `removed_count`, `corrections_resolved`, `error` | PK id; (source, started_at desc) |
| `audit_log` | `id identity`, `actor_type`, `actor_id`, `action`, `payload jsonb`, `created_at` | admin actions only (device paired/revoked, correction dismissed, event deleted). No secrets in payload |

```sql
CREATE TABLE device_events (
  id            bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY, -- receive order = replay order
  event_id      uuid NOT NULL UNIQUE,          -- generated on the tablet; the idempotency key
  device_id     uuid NOT NULL REFERENCES devices(id),
  device_seq    bigint NOT NULL,               -- diagnostics and ordering inside one batch
  type          text NOT NULL,
  payload       jsonb NOT NULL,
  occurred_at   timestamptz NOT NULL,          -- tablet clock
  received_at   timestamptz NOT NULL DEFAULT now(),
  projection    text NOT NULL DEFAULT 'pending'
                CHECK (projection IN ('pending','applied','skipped','failed')),
  projection_note text
);
CREATE INDEX ON device_events (device_id, device_seq);
CREATE INDEX ON device_events (projection) WHERE projection <> 'applied';

CREATE TABLE registrations (                   -- projection, one row per competitor per event
  event_id uuid NOT NULL, eol_code text NOT NULL,
  course_id uuid,                              -- NULL = undecided ("?")
  competition_group_id uuid NOT NULL,
  price_cents integer NOT NULL, paid_cents integer NOT NULL,
  payment_method text NOT NULL CHECK (payment_method IN ('cash','debt','transfer','other')),
  payment_group_id uuid,                       -- who paid; replaces "other(<name>)"
  device_id uuid NOT NULL,
  registered_at timestamptz NOT NULL,          -- tablet clock, first save
  changed_at timestamptz NOT NULL,             -- tablet clock, last applied event
  cancelled_at timestamptz,
  last_device_event_id bigint NOT NULL,
  updated_at timestamptz NOT NULL DEFAULT now(), rev bigint NOT NULL DEFAULT 0 UNIQUE,
  PRIMARY KEY (event_id, eol_code)
);
CREATE INDEX ON registrations (eol_code);
CREATE INDEX ON registrations (payment_group_id, eol_code)
  WHERE payment_group_id IS NOT NULL AND cancelled_at IS NULL;
```

Two deliberate choices:

- **References that arrive from a tablet are not enforced** (`registrations.event_id`, `course_id`, `competition_group_id`, `payment_group_id`, `eol_code`). They are indexed and joined with `LEFT JOIN`. A registration where money changed hands must never fail to store because of a constraint. References between portal-owned tables stay enforced.
- **`device_events.event_id` is the idempotency key, not `(device_id, seq)`**, and the acknowledgement is "HTTP 200 means every event in this request is stored". No sequence arithmetic on the server, so bug 3 cannot recur.

"Compensation used" is `count(DISTINCT event_id)` over `registrations` by `(payment_group_id, eol_code)` where not cancelled and the event is not deleted. Because registrations flow down, the tablet can compute the same count and the "has competed before" group locally, including its own unsent registrations; the portal sends no derived counts.

### Revisions for the downward feed

```sql
CREATE SEQUENCE sync_rev;                      -- keep CACHE 1
CREATE FUNCTION bump_rev() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  PERFORM pg_advisory_xact_lock(4711);         -- instant if this transaction already holds it
  NEW.rev := nextval('sync_rev');
  NEW.updated_at := now();
  RETURN NEW;
END $$;
-- for every S table T:
CREATE TRIGGER T_rev_ins BEFORE INSERT ON T FOR EACH ROW EXECUTE FUNCTION bump_rev();
CREATE TRIGGER T_rev_upd BEFORE UPDATE ON T FOR EACH ROW
  WHEN (OLD.* IS DISTINCT FROM NEW.*) EXECUTE FUNCTION bump_rev();
```

- **Trigger, not application code.** It cannot be forgotten, it covers bulk upserts and manual SQL, and the `WHEN` clause means a no-op update sends nothing. Drizzle-kit does not manage triggers; they live in a hand-written migration.
- **Feed query:** `SELECT … FROM T WHERE rev > $after ORDER BY rev LIMIT $n`, one index range scan. An idle poll costs eleven index probes instead of rebuilding the whole payload. Each row carries `deleted = (deleted_at IS NOT NULL)`. With `after = 0`, add `AND deleted_at IS NULL`.
- **Deletes are soft everywhere** (`deleted_at`, which bumps `rev`). One mechanism, no tombstone table. It also keeps the names of deleted groups and events resolvable on old registrations, and it makes "restore event" trivial. Cost: admin queries filter `deleted_at IS NULL`; two cascades (event → courses, group → members) are done by hand.
- **Out-of-order commit race.** A sequence alone is unsafe: transaction A takes 100, B takes 101 and commits, a tablet reads up to 101, A commits, row 100 is never sent. Fix: every transaction that writes an S table holds one transaction-level advisory lock until commit, so revisions become visible in order and the committed set is always a prefix. The trigger takes the lock as a safety net; application code takes it first through one helper, `writeTx(fn)`, because a trigger-only lock is acquired after the row lock and two writers could deadlock. Write volume is tiny (one tablet, a few admins, one import), so a global write lock costs nothing noticeable.
- A sequence is used rather than a counter row because the import assigns thousands of revisions in one transaction; updating one counter row that many times is quadratic.
- `ON CONFLICT` upserts burn sequence values for untouched rows. Gaps are harmless; tablets must treat `rev` as 64-bit.

---

## 4. Projection logic

`ingestEvents(deviceId, events)` runs in one `writeTx`. For each event in `device_seq` order: insert into `device_events` with `ON CONFLICT (event_id) DO NOTHING`; if inserted, project inside a savepoint (Drizzle nested transaction). A projection error rolls back the savepoint and marks the event `failed` with the message; the event is still stored and still acknowledged. A payload that fails its Zod schema is stored the same way. Nothing a tablet sends for business reasons is ever rejected; only bad credentials or a malformed envelope are.

| Event | Projection | Edge cases |
|---|---|---|
| `registration_saved` | Upsert `registrations` on `(event_id, eol_code)`; clear `cancelled_at`. Apply only if `occurred_at >=` the row's `changed_at`, else mark `skipped` (superseded). If `eol_code` is unknown, insert a bare competitor row first. | **Event deleted on the portal:** still projected; the event row exists (soft-deleted). The events page gets a "Deleted" filter showing such events with their registration count and a Restore action. `/live` ignores them. Unknown course or group id: stored as sent, shown as "unknown". |
| `registration_cancelled` | Set `cancelled_at` (same ordering rule). Row is kept. | No row: `skipped`. A later save re-activates. |
| `competitor_corrected` | Upsert `competitor_corrections` on `(eol_code, field)`: new value, `status = 'open'`, `source_value_before` = current official value. | Official value already equals it: store as `resolved`. Unknown competitor: create bare row first. |
| `competitor_added` | If `eol_code` is new: insert competitor with empty names and `source_first_seen_at = NULL`, and store the desk's gender and birth year as two open corrections. If a reserved code: set `claimed_at`, `claimed_by_device`. | **Code already in the register** (self-service beat the desk, or a typo hit a real person): official fields are not touched; corrections are created only where the desk values differ, which puts the collision in front of an admin. Fixes bug 5. Reserved code already claimed: accepted, noted in `projection_note`. |
| `payment_group_member_added` | Upsert member with `deleted_at = NULL`, no override, no limit. | Group deleted, unknown or automatic: `skipped`; the registration still records who paid. |

**New competitor later appears in the import:** the ordinary upsert fills names, club, cards, official gender and birth date and sets `source_first_seen_at`. The auto-resolve step (section 5) then closes the desk's two corrections if they match and leaves them open if they do not. No special code path.

**Correction the import later matches:** resolved. **Contradicts** (register changes to a third value): stays open; the page shows the new register value beside the desk value, and `source_value_before` shows that the register moved.

Full rebuild, if ever needed: truncate the projections, replay `device_events ORDER BY id`.

---

## 5. Desk corrections

**Model:** `competitor_corrections` above. One row per competitor and field; a newer correction replaces the value and reopens it; history is in `device_events`. `competitors` always holds the official values, so an import can never overwrite a correction and a correction never hides what the register says.

**Override:** effective value = open correction if present, else official value. Recommendation: send official values and open corrections down as two feeds and let the tablet overlay. The tablet needs that overlay anyway for corrections made offline, so there is one mechanism for local and remote corrections. Resolving or dismissing bumps the correction's `rev`, and tablets drop the overlay.

**Auto-resolve, exact place:** inside the import's write transaction, for both XML and CSV, after the last upsert batch and the removal step, before the `import_runs` row is written:

```sql
UPDATE competitor_corrections c
SET status = 'resolved', resolved_at = now(), resolved_by = 'import'
FROM competitors p
WHERE c.status = 'open' AND p.eol_code = c.eol_code
  AND ( (c.field = 'gender'     AND p.gender = c.value)
     OR (c.field = 'birth_date' AND p.birth_date::text LIKE c.value || '%') );
```

It runs over all open corrections (a few dozen rows), not only changed competitors, so it is idempotent. The `LIKE` makes a year-only correction resolve when the official date has that year. CSV carries gender and birth date, so a fix at the federation resolves within five minutes during an event.

**Page `/dashboard/corrections`** (menu item with the open count):

| Tab | Rows | Columns | Actions |
|---|---|---|---|
| Open (default) | `status = 'open'`, competitor in register | EOL code, name, field, register value (`—` if empty), desk value, corrected at, device, "register changed since" flag | Dismiss (confirm): the desk was wrong, stop overriding |
| New at desk | competitors with `source_first_seen_at IS NULL` | EOL code, gender and birth year as entered, first event, reserved or typed | none; they leave the list when the register has them |
| History | resolved, dismissed | as Open, plus resolved at and by | none |

Page-level: "Import now" (the existing manual import) and Excel export of the Open tab, since fixing the source usually means sending the list to someone.

---

## 6. Info pages

**Store and send the Tiptap JSON document only** (`info_pages.doc jsonb`, from `editor.getJSON()`; the editor loads it back through `content`). Drop HTML. A native app can walk a typed tree; it cannot safely render HTML. Validate the document on save with a recursive Zod schema that whitelists node and mark types and restricts link `href` to `http`, `https`, `mailto`.

What `components/tiptap-templates/simple/simple-editor.tsx` can produce today (StarterKit 3.22 without its `horizontalRule`, plus custom `HorizontalRule`, `TextAlign`, `TaskList`, `TaskItem`, `Highlight` multicolor, `Typography`, `Superscript`, `Subscript`, `Selection`):

| Kind | Type | Attributes |
|---|---|---|
| node | `doc`, `text`, `hardBreak`, `horizontalRule`, `blockquote`, `bulletList`, `listItem`, `taskList` | none |
| node | `paragraph` | `textAlign`: left, center, right, justify, null |
| node | `heading` | `level` 1–6 (toolbar offers 1–4; `#####` typing or paste gives 5–6), `textAlign` |
| node | `orderedList` | `start` (default 1), `type` (null, `1`, `a`, `A`, `i`, `I`) |
| node | `taskItem` | `checked` bool; nesting allowed |
| node | `codeBlock` | `language` (string or null); plain text only |
| mark | `bold`, `italic`, `strike`, `underline`, `code`, `superscript`, `subscript` | none |
| mark | `link` | `href`, `target`, `rel`, `class`, `title` |
| mark | `highlight` | `color` |

Not in the document model: `Typography` (only substitutes characters such as — … “ ” ½), `Selection`, undo/redo, cursors, trailing node. Not enabled although the files exist: images (`image-node`, `image-upload-node`), text colour, node background.

Two things to fix in the editor:

- **Highlight colour is stored as a CSS variable string**, for example `var(--tt-color-highlight-yellow)`, not a colour. Pass hex values to `ColorHighlightPopover` (`#dcfce7`, `#e0f2fe`, `#ffe4e6`, `#f3e8ff`, `#fef9c3` are today's light-theme values) and validate `^#[0-9a-f]{6}$`.
- **Shrink the renderer's job.** Remove code block, inline code, task list, superscript, subscript, and limit headings to 1–4 (`StarterKit.configure({ codeBlock: false, code: false, heading: { levels: [1,2,3,4] } })`). The native renderer then supports: paragraph, heading 1–4, bullet and ordered list, blockquote, rule, line break, bold, italic, strike, underline, link, highlight, alignment. Unknown node: render its text.

---

## 7. Migration and start-up

1. `lib/db/schema.ts` is the only schema definition. `drizzle.config.ts`: `out: "./drizzle"`. Script `db:generate` = `drizzle-kit generate` (needs no database). Remove `db:push`; it bypasses migrations.
2. `drizzle/0000_*.sql` generated from the schema. `drizzle/0001_sync_rev.sql` written by hand (`drizzle-kit generate --custom`): sequence, `bump_rev()`, two triggers per S table. Both are committed.
3. `instrumentation.ts` `register()`, Node runtime only, in order:
   - `migrate(db, { migrationsFolder: process.env.MIGRATIONS_DIR ?? path.join(process.cwd(), "drizzle") })` from `drizzle-orm/node-postgres/migrator`; `process.exit(1)` on failure, as today.
   - Bootstrap admin (below).
   - Start the import tick.
4. **Standalone build.** `migrate()` reads `meta/_journal.json` and the `.sql` files with `fs` at run time (`drizzle-orm/migrator.js`), so Next's file tracing does not copy them. Add to the Dockerfile runner stage: `COPY --from=builder /app/apps/portal/drizzle ./apps/portal/drizzle`. The standalone `server.js` calls `process.chdir(__dirname)` (confirmed in `next/dist/build/utils.js`), so `process.cwd()/drizzle` resolves in the image and under `next dev`.
5. Delete `ensurePortalSchema()` and its call inside `withTransaction`.

Facts about Drizzle's migrator worth knowing: all pending migrations run in one transaction; it takes no lock (fine with one container); it decides what is pending by comparing the journal timestamp with the latest applied one, so a migration merged with an older timestamp is silently skipped. Always generate migrations on the main line.

**Default admin.** At start-up, only if `admin_users` is empty: create one from `PORTAL_DEFAULT_ADMIN_USERNAME` / `_PASSWORD`. If the password variable is missing, generate a random one and print it once to the log. Remove the hard-coded `admin123` fallback and the `ensureDefaultAdminUser()` call inside `authorize`. Environment values never overwrite an existing user.

**Image.** `node:20-alpine` is past end of life (April 2026); use `node:24-alpine` and add `USER node`. CI path filter covers only `apps/portal/**`; add `packages/**` unless the packages are removed.

---

## 8. Security clean-up

| Finding | Fix |
|---|---|
| `middleware.ts` sends `Access-Control-Allow-Origin: *` on every `/api` route, admin included | Delete the middleware. A native tablet client needs no CORS |
| Device credential is an 8-character key, permanent, no rate limit | Pairing: 8-character one-time code, valid 15 minutes, stored hashed, exchanged at `api/device/pair` for a 32-byte random token; only `sha256(token)` stored; `Authorization: Bearer`. Re-pairing replaces the token; revoke clears it. Throttle failed pair attempts in memory |
| Plaintext device key written to `audit_log.payload` and returned by `GET api/admin/devices` on every page load | Show the pairing code once; store no secret anywhere |
| Fallback admin `admin` / `admin123`, created lazily at first login | Section 7 |
| No login throttling; unknown usernames answer faster than known ones | In-memory throttle per username and address; run scrypt against a dummy hash when the user is missing |
| Each admin route must remember to call `requireAdminSession()` (all do today) | Wrap handlers in `adminRoute(handler)`; add a test that every export under `app/api/admin` answers 401 without a session |
| Whole sync request is one transaction; one bad item blocks the tablet forever | Section 4: store always, project in savepoints |
| Unbounded request bodies (`heartbeat.metadata` is `z.record(z.any())`, outbox arrays unlimited) | Cap events per push (for example 500) and string lengths in Zod; check `Content-Length` |
| Info page HTML stored unsanitised and injected with `dangerouslySetInnerHTML` in an app whose content security policy is off | Section 6: validated JSON |
| `api/live` hides failures as `count: 0` | 503; page keeps the last value and marks it stale |
| `xlsx` 0.18.5 from npm has known parsing vulnerabilities that are fixed only in the vendor's own distribution | Usage here is write-only in the browser, so not exposed; keep it write-only |
| Hard-coded database credentials as fallback in `lib/db.ts` | Require `DATABASE_URL` when `NODE_ENV=production` |
| Container runs as root on an end-of-life Node | Section 7 |
| Import `fetch` has no explicit timeout | `AbortSignal.timeout` |

---

## 9. Test strategy without Docker

**Tooling:** Vitest plus `@electric-sql/pglite` as dev dependencies, using `drizzle-orm/pglite` and `drizzle-orm/pglite/migrator`. Each test file creates an in-memory database and applies the real `drizzle/` folder, so the migrations themselves are under test.

**Checked by running it** (PGlite 0.6.3 with Drizzle 0.44.7, in the scratchpad): `migrate()` from a folder, twice; a sequence; the plpgsql trigger above including its `WHEN` clause; `pg_advisory_xact_lock` and `pg_try_advisory_lock`; `gen_random_uuid()`; `text[]`; `jsonb`; `ON CONFLICT … DO UPDATE … WHERE`; savepoints through nested Drizzle transactions; 50,000 inserts through the trigger in 0.8 s. Start-up plus migration took about 1.1 s. All passed.

**What it cannot cover:**
- PGlite is a single connection, so the commit-order race and lock blocking cannot be exercised.
- It reports PostgreSQL 19; production is 16. Syntax newer than 16 would pass locally and fail in production.
- It is not the `pg` driver (for example `bigint` comes back as a string from `pg` in raw queries).

So: the same suite also runs in GitHub Actions against a `postgres:16` service container (the harness uses `pg` when `TEST_DATABASE_URL` is set), plus one two-connection test for the race.

**Design for testability:** data functions take the database or transaction as a parameter (the import and outbox code already do). Route handlers stay thin: parse, authenticate, call a function. Route tests call the exported `POST`/`GET` with `@/lib/db` mocked to the PGlite instance.

**Tests to write:**
1. Migrations apply to an empty database and re-apply cleanly; every table with a `rev` column has both triggers.
2. Revisions: insert and update bump, no-op update does not, soft delete does; paging the feed returns each row once, in order.
3. Ingest: the same batch twice gives one row per event and the same projection; a batch with one bad event applies the others and flags the bad one.
4. Every projection and every edge case in section 4.
5. Import: XML and CSV fixtures (compressed variants, `1993-00-00`, gender `N`); a second identical run changes nothing and bumps no revision; CSV does not clear club or cards; the removal guard; auto-resolve; a desk-added competitor adopted by the import.
6. Money: euro input to cents and back; CSV euro column to cents.
7. Pairing: code is single-use and expires; token authenticates; revoke works.
8. Admin guard (section 8) and info page validation (unknown node, `javascript:` link).

Contract: keep golden JSON files for each event type and feed row in a top-level folder; the portal parses them with Zod, the tablet's tests deserialise the same files.

---

## 10. Order of work

1. **Clear the ground.** Delete the routes, pages and packages marked delete, and `middleware.ts`. Write the new `schema.ts`, generate `0000`, hand-write `0001`, switch `instrumentation.ts` to `migrate()`, add the Dockerfile `COPY`. Add Vitest + PGlite with tests 1 and 2.
2. **Device identity.** `devices`, `api/device/pair`, bearer authentication, a minimal devices page (create, show code, revoke). Admin bootstrap.
3. **Push.** `writeTx`, `ingestEvents`, the five projections, `api/sync/push`, tests 3 and 4. A tablet can now upload and nothing is lost.
4. **Pull.** `changesSince` for the eleven feeds, `api/sync/pull`. Working two-way sync, with events and groups seeded by a script.
5. **Import** on the new schema with the single tick and auto-resolve; test 5.
6. **Admin pages back**, in the order tablets need the data: events and courses, competition groups, payment groups and members, map preferences, reserved codes, info pages (JSON), competitors search, event registrations with Excel, `/live`.
7. **Corrections page.**
8. Remaining security items and the PostgreSQL 16 CI job.

---

**Not checked:** I did not run the portal, a standalone build, or a Docker image; the standalone path claim rests on Next's source, and the seven bugs in section 2 rest on reading the code. The commit-order fix cannot be proven on PGlite and needs the two-connection CI test.
**Decisions for the owner or the protocol agent:** tablets overlaying corrections themselves (two feeds) rather than receiving merged values; registrations and their history flowing down so tablets count compensation locally; trimming the info-page editor.
