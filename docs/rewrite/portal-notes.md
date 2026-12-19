# Portal: conventions for the new data layer

For anyone (person or agent) changing `apps/portal`. The rules also sit in the header of `lib/db/schema.ts`.

## Helpers

| File | What |
|---|---|
| `lib/db.ts` | `type Db` (database or transaction; data functions take it as their first argument), `db`, `writeTx(fn)`, `isUuid(value)` |
| `lib/session.ts` | `adminRoute<P>(handler)`: wraps an admin API handler and enforces the admin session. Example: `app/api/admin/devices/[id]/revoke/route.ts` |
| `lib/money.ts` | `eurosToCents`, `optionalEurosToCents`, `centsToEuros`, `formatCents`. APIs and the database speak integer cents; convert at the form edge. |
| `lib/vouchers.ts` | `voucherUsage(db, { paymentGroupId?, eolCode? })`: vouchers left and used per group and competitor, and which event used each. The only place that decides "used". |
| `lib/payment-groups.ts`, `lib/map-preferences.ts`, `lib/reserved-codes.ts` | Data functions behind those admin routes (members, giving and removing vouchers, the "to settle" list, CSV import as a diff) |
| `lib/events.ts`, `lib/competition-groups.ts`, `lib/info-pages.ts` | Events and courses (soft delete, restore), competition groups, info pages (the Tiptap document validator) |
| `lib/competitors.ts`, `lib/source-competitors.ts`, `lib/source-competitor-csv.ts`, `lib/source-competitor-scheduler.ts` | Directory search; the import from the federation register (XML and CSV) and its one-minute tick |
| `lib/corrections.ts` | Desk corrections: list, dismiss, auto-resolve when the register agrees |
| `lib/login.ts` | Admin login check with throttling |
| `lib/old-portal.ts` | First start on the old version's database: sets its tables aside in the schema `old_portal`, keeps the admin users |
| `lib/sync/changes.ts` | `lanes` (collection → table → body), `changesSince`, `syncHeads`, `rotateEpoch` |
| `lib/sync/ingest.ts` | `ingestEvents(tx, deviceId, streamId, events)`: stores device events and applies them |
| `lib/sync/protocol.ts` | Zod schemas of the sync protocol, tested against `protocol/fixtures/` |
| `lib/devices.ts` | Pairing codes, device tokens, device authentication |

## Rules

1. **Every write to a table that tablets download goes through `writeTx`.** It takes the portal-wide lock that keeps revision numbers in commit order (`protocol.md` 5.1).
2. **Never write `rev` or `updated_at`.** A trigger does. An update that changes nothing sends nothing to tablets.
3. **Never `DELETE` from a downloaded table.** A trigger rejects it. Set `deletedAt: new Date()`; restore with `null`. Registrations use `cancelled_at`; corrections use `status`.
4. There are no cascades. Soft-delete an event's courses and a group's members and vouchers by hand.
5. An upsert onto a soft-deleted row must set `deletedAt: null`.
6. Ids that arrive from tablets on `registrations` (event, course, group, payment group, voucher, EOL code) are not foreign keys. `LEFT JOIN` them and show "unknown" when missing.
7. **Schema changes are migrations.** Edit `schema.ts`, run `pnpm db:generate`, commit the new file in `drizzle/`. Never edit an existing migration. Migrations are applied automatically when the portal starts; nothing may need a manual step.
8. A new downloaded table also needs a hand-written migration with its three triggers (`drizzle-kit generate --custom`) and an entry in `lanes`. `test/migrations.test.ts` fails otherwise.

## Tests

```
cd apps/portal && pnpm test
```

Vitest with PGlite (an in-process PostgreSQL), so no database server is needed. Import `resetData`, `query`, `testDb` from `test/harness.ts`. `@/lib/db/connection` and `@/auth` are mocked in `test/setup.ts`. With `TEST_DATABASE_URL` set, the suite runs against that real PostgreSQL **and wipes it**.

`test/admin-guard.test.ts` finds every route under `app/api/admin` and requires a 401 without a session.

## Downloaded tables

`competitors`, `competitor_corrections`, `events`, `courses`, `competition_groups`, `payment_groups`, `payment_group_members`, `vouchers`, `map_preferences`, `reserved_codes`, `info_pages`, `registrations`.

Other tables: `admin_users`, `devices`, `device_streams`, `device_events`, `sync_meta`, `import_runs`, `audit_log`.

## After restoring the database from a backup

Tablets put back what the backup lacks by themselves: each keeps its whole event log, sees that the portal acknowledges less than before, and uploads the missing events again.

What they cannot see is that the portal's own data went back in time. Right after the restore, before anyone edits anything in the portal, make every tablet download everything again:

```sql
update sync_meta set epoch = gen_random_uuid();
```

The same can be done on one tablet from its settings ("Laadi kõik uuesti").
