# 04 — Sync protocol: event-sourced communication between tablet and portal

## 0. The design in six rules

1. **The tablet's truth is an append-only local event log.** A save is one SQLite transaction: append the event(s), update the local projections. Nothing on the save path touches the network.
2. **Sync state is one integer.** Everything with `seq <= acked_seq` is on the server. There is no per-row status.
3. **Two independent channels.** Up: `POST /events` sends the un-acked tail of the log. Down: `GET /changes` pulls a versioned row feed of everything the portal owns or derives. Neither waits for the other.
4. **Events carry full state, not deltas.** Applying one is an upsert, so duplicates and replays are harmless.
5. **The server never refuses an event because of its content.** It stores, acknowledges, then projects. What it cannot apply is quarantined and listed, so one bad event cannot block the stream.
6. **Every ordering number on the server is allocated under a row lock held until commit.** Numbers become visible in commit order, which removes the out-of-order-commit race by construction.

## 1. Event taxonomy (facts that originate on the tablet)

The envelope is identical in the tablet log, on the wire and in the server store:

```json
{"id":"01940a6e-7c1b-7d3a-9f42-5b1c0e9a2d11","seq":42,"type":"registration.saved","v":1,
 "at":"2026-12-19T07:14:03.120Z","payload":{}}
```

`id` is a UUIDv7 minted on the tablet. `seq` is the position in the stream, gapless from 1. `v` is the payload version of that type; events live forever, so old shapes need upcasting. `at` is the tablet clock in UTC, for display only, never for ordering.

| Type | Payload | Semantics |
|---|---|---|
| `registration.saved` | `eventId, competitorId, courseId (null = "?"), competitionGroupId, priceCents, paidCents, paymentMethod (cash, debt, transfer, group), payingGroupId (non-null only when method is group)` | Full state after the save. Upsert. |
| `registration.cancelled` | `eventId, competitorId` | Marks it cancelled. The row stays as a tombstone. |
| `competitor.added` | `competitorId (the EOL code), birthYear, gender, codeSource (reserved, manual)` | Creates a provisional competitor without a name. Consumes the reserved code. |
| `competitor.corrected` | `competitorId, gender?, birthDate?, sourceSeen (the register values the tablet had)` | Desk correction. Only corrected fields are present; each is state-carrying. |
| `group.member_added` | `paymentGroupId, competitorId` | Idempotent add. |

```json
{"eventId":"ev_1219","competitorId":"10452","courseId":"c_81","competitionGroupId":"cg_n21",
 "priceCents":700,"paidCents":0,"paymentMethod":"group","payingGroupId":"pg_school7"}
```

- **A registration's identity is its natural key `(eventId, competitorId)`.** That is the business rule (at most one per competitor per event), so there is no separate registration ID to duplicate or reconcile.
- **A change is another `registration.saved`** with the new full state. A cancellation is `registration.cancelled`. Registering again is another `saved`.
- **History is the log itself**: every event for that key, in order.
- **The price is a recorded fact.** The tablet computes it once; the server never recomputes it. Pricing logic exists in one place.
- One save may append several events, in dependency order: `competitor.added`, `group.member_added`, `registration.saved`.
- Heartbeat, selected event and settings are not facts and are not logged.

## 2. Stream identity, ordering, idempotency, acknowledgement

**`streamId`** is a UUID minted when the local database is created. It identifies one database lifetime, not the device credential, so a reinstall's `seq` 1 can never collide with old data. (Today idempotency is keyed on device and sequence, and a conflict is acknowledged as stored. After a reinstall with the same key that looks able to drop new registrations silently.)

The tablet sends the tail from `acked_seq + 1`, plus its `headSeq`. The server handles the request in one transaction under a row lock on the stream. `S` is the stored head:

| Incoming | Action |
|---|---|
| `seq <= S`, same `id` as stored | Duplicate. Skip. |
| `seq <= S`, different `id` | Fork. Reply `409 stream_forked {forkSeq}`. Store nothing. |
| `seq = S + 1` | Append. |
| `seq > S + 1` | Gap. Stop. |
| After the batch, `S > headSeq` | Fork at `headSeq + 1`: the server holds events this tablet lacks. |

The reply is `ackedSeq`: the last event of the batch that matched or was appended, or `min(S, headSeq)` if none was. The tablet stores it **unconditionally, even when it is lower than before**.

| Failure | Outcome |
|---|---|
| Duplicate delivery, lost response | IDs match, events are skipped, the ack is repeated. |
| Partial batch | A request commits atomically or not at all. If it contains a gap, only the contiguous prefix is stored and acked. |
| Reinstall | New stream. Old registrations return through the feed (section 3). |
| Server restored from an older backup | `ackedSeq` comes back lower; the tablet rewinds and resends. This works because **the tablet never prunes its log** (about 10 MB a year). |
| Tablet restored from a backup, or a cloned image | The server detects the fork. The tablet mints a new `streamId` and sets `stream_base = forkSeq - 1` (wire `seq` = local `seq` minus `stream_base`). Events before the fork are already stored; later ones upload as a new stream. No local row is rewritten. |
| Both restored | Not covered automatically (section 11). |

Order across streams is the server's `position` (arrival order); the last writer wins per key. That keeps a replacement tablet safe. It is not a multi-tablet merge policy.

## 3. Reference data (portal → tablet)

**One outbound feed table**, a device-facing projection of the portal's ordinary tables:

```sql
feed(collection text, key text, lane smallint, version bigint, deleted boolean,
     body jsonb, body_hash bytea, PRIMARY KEY (collection, key), UNIQUE (lane, version))
feed_head(id = 1, version bigint, epoch uuid)
```

Every portal mutation calls `feedPut(tx, collection, key, body or null)` inside the mutation's own transaction. An unchanged hash gets no new version. A delete writes a tombstone, kept forever.

| Collection | Key | Lane |
|---|---|---|
| `event`, `course`, `competitionGroup`, `paymentGroup`, `groupMember`, `mapPreference`, `infoPage` | own ID | core |
| `reservedCode` (available codes; tombstone when used) | code | core |
| `registration` (all events, cancelled included) | `eventId:competitorId` | core |
| `correction` (open ones; tombstone when resolved or dismissed) | `competitorId:field` | core |
| `competitor` (source values, plus `provisional`) | competitorId | bulk |

- **Incremental pull**: `WHERE lane = $1 AND version > $2 ORDER BY version LIMIT $3`. One integer cursor per lane.
- **Lanes**: core is small and arrives in seconds; the 50,000 competitors page in afterwards. A renamed course never queues behind the directory.
- **Bootstrap** is the same query from cursor 0. A page and its new cursor are one SQLite transaction, so an interrupted transfer loses at most one page. Page size adapts: 500 to start, doubling to 2,000 when a page takes under 3 seconds, halving on a timeout. At 2,000 rows a page is about 60 KB gzipped and the directory about 25 pages. `remaining` in the response drives a progress bar. Registration by typed code works as soon as core has arrived.
- **Long offline costs nothing extra.** The feed holds current rows, not a change history, so catching up is bounded by table size. There is no "too old, take a snapshot" branch.
- **The commit-order race.** With a plain sequence, A takes 100, B takes 101 and commits first, a reader moves to 101, then A commits and 100 is never seen. Here versions come from `UPDATE feed_head SET version = version + $n RETURNING version`. The row lock lasts until commit, so versions are allocated and become visible in the same order: a reader that sees `v` has seen every lower version. A rollback returns the numbers. The cost is serialised feed writers, irrelevant at this scale. The directory import computes its diff first and holds the lock only while writing changed rows.
- **Server restore.** Every response carries `epoch`. On a mismatch the tablet resets both cursors and pulls again with mark-and-sweep: rows are stamped as they arrive, and unstamped rows are deleted when the lane completes. Tables are never emptied, so the app stays usable. The restore runbook rotates the epoch. As a backstop the server rotates it when a tablet presents a cursor beyond the feed head, or a batch that starts beyond the stored stream head (the tablet holds an ack the server no longer remembers giving). "Refresh competitors" reuses the mechanism.
- **Local changes are protected from stale feed rows.** Tables writable on the tablet carry `pending_seq`. A feed row is skipped while the local row has `pending_seq > acked_seq`; otherwise it is upserted or deleted. Once the event uploads, the server's state for that key is at least as new, so both sides converge.
- **Corrections.** Effective value = open correction if present, otherwise source value, evaluated on read on both sides. The directory import resolves a correction when the source equals it; that tombstone makes tablets fall back to the source. An admin "dismiss" does the same.
- **Derived on the tablet, not sent.** Compensation used = `COUNT(DISTINCT event_id)` over local registrations with that `paying_group_id` and competitor, not cancelled. Auto-group members = distinct competitors in the registrations table. Both are exact offline and include the tablet's unsynced work. Group rows change only when an admin edits them, so the server stops recomputing group payloads on every sync.

## 4. Wire protocol

Three endpoints under `/api/sync/v1/`. JSON, `Authorization: Bearer <token>` (except `pair`), gzipped responses, no CORS headers. The protocol version is in the path.

Why not one endpoint: a 1 KB upload must not queue behind a download; the two need different timeouts; and today a response that fails to parse also loses the acknowledgement. Separate channels isolate those failures.

**Upload, which is also handshake and heartbeat.** At most 200 events or 256 KB.

```json
POST /api/sync/v1/events
{"streamId":"0193e5a2-0c1d-7e2f-8a3b-4c5d6e7f8091","headSeq":43,"sentAt":"2026-12-19T07:14:05.000Z",
 "app":{"version":"2.0.3","os":"windows"},
 "status":{"pending":1,"lastError":null,"cursors":{"core":88231,"bulk":88190}},
 "events":[{"id":"01940a6e-7c1c-7a10-b1c2-0d9e8f7a6b5c","seq":43,"type":"registration.saved","v":1,
   "at":"2026-12-19T07:14:03.120Z","payload":{"eventId":"ev_1219","competitorId":"10452","courseId":"c_81",
   "competitionGroupId":"cg_n21","priceCents":700,"paidCents":0,"paymentMethod":"group","payingGroupId":"pg_school7"}}]}

200 {"ackedSeq":43,"serverTime":"2026-12-19T07:14:06.210Z","epoch":"b7c1d2e3-0000-4000-8000-1a2b3c4d5e6f",
     "feedHead":{"core":88240,"bulk":88190}}
```

`feedHead` tells the tablet whether a pull is needed. `status` replaces the heartbeat request.

**Pull.**

```json
GET /api/sync/v1/changes?lane=bulk&since=88190&limit=2000&epoch=b7c1d2e3-0000-4000-8000-1a2b3c4d5e6f

200 {"epoch":"b7c1d2e3-0000-4000-8000-1a2b3c4d5e6f","next":88192,"hasMore":true,"remaining":41233,"rows":[
  {"c":"competitor","k":"10452","ver":88191,"body":{"firstName":"Mari","lastName":"Tamm","gender":"female",
     "birthDate":"1987-04-12","club":"OK Ilves","siCards":["8123456"],"provisional":false}},
  {"c":"competitor","k":"99120","ver":88192,"del":true}]}
```

**Errors** are `{"error":{"code":"...","message":"..."}}`:

| HTTP | Code | Tablet reaction |
|---|---|---|
| 401 | `device_revoked`, `token_invalid` | "Needs pairing". Stop syncing; keep working and logging. |
| 409 | `stream_forked` | New stream (section 2). Retry at once. |
| 409 | `feed_reset` | Reset cursors, mark-and-sweep. |
| 413 | `batch_too_large` | Halve the batch. |
| 426 | `protocol_unsupported` | "Needs update". Stop syncing; keep working and logging. |
| 404 with no error body | | Wrong URL, or the portal is older than the app. Same as 426. |
| 429 | `rate_limited` | Honour `Retry-After`. |
| 400 | `bad_request` | A bug. Show the detail; retry at the slowest backoff. |
| 5xx, timeout, network | | Backoff. |

Timeouts: connect 5 s, upload 15 s total, page 30 s total.

## 5. Device authentication and pairing

1. Portal, Devices, "Add tablet": the admin names it and the portal shows a **pairing code** of 8 characters (Crockford base32, `K7QM-2XPD`), valid 15 minutes, usable once.
2. Tablet settings: portal URL and the code. `POST /pair {"code":"K7QM2XPD","app":{...}}` returns `{"deviceId":"...","deviceName":"Tahvel 1","token":"ord_<43 base64url characters>"}`.
3. The token is 256 random bits. The portal stores only its SHA-256 and cannot show it again. The tablet keeps it in Windows Credential Manager (`keyring` crate), not in the SQLite file, so a database backup does not carry the credential.

The typing effort equals today's. What is typed is short-lived, single-use and rate-limited (5 attempts a minute per address, one uniform failure response); the lasting credential is never typed or displayed. Revocation is per device. Re-pairing continues the same stream, because the stream belongs to the database. The portal URL must be `https://` (plain HTTP for localhost only).

## 6. Server side

```sql
device_streams(stream_id PK, device_id, head_seq, created_at)
device_events(position bigint PK,     -- allocated from a locked counter row, like feed versions
              id uuid UNIQUE, stream_id, seq, UNIQUE (stream_id, seq),
              type, v, at, payload jsonb, device_id, received_at, clock_offset_ms,
              apply_status,           -- pending, applied, quarantined
              apply_error)
```

A trigger forbids `DELETE`, and `UPDATE` of anything but the two apply columns.

- **Ingest** validates only the envelope, appends and commits. The ack depends on nothing else.
- **The projector** runs after ingest in the same request, at start-up and on a 30-second timer. It takes the `feed_head` lock (2-second timeout; if busy, the next run catches up), reads `position > last_applied` in order, applies each event in a savepoint, marks it `applied` or `quarantined`, and calls `feedPut`.

| Projection | Kind | Rebuild |
|---|---|---|
| `registrations` (key `event_id, competitor_id`; state, `cancelled`, first and last time) | Pure | Truncate, replay by position. |
| `corrections` (key `competitor_id, field`; value, source seen, status) | Pure | Replay, then resolve against current source data. |
| Group member added, reserved code used, provisional competitor | Idempotent side effect on an admin-owned table; the row records `added_by_event` | Applied once. Skipped in a rebuild, so replay cannot resurrect what an admin later removed. |

After a rebuild the feed is refreshed by hash comparison, so tablets receive only real differences. `/live` counts rows in `registrations`.

| Event the server cannot apply cleanly | Handling |
|---|---|
| Unknown type, or payload fails its schema | Quarantined. Retried after a portal upgrade. |
| Registration for an archived event, or a removed course or group | Applied. IDs are soft references; the portal shows "(removed)". |
| Registration for a competitor not in the directory | Applied, and a provisional competitor is created. Money taken is never dropped. |
| Member added to a deleted group; reserved code already used | Quarantined with a reason. The registration itself is applied. |

A portal page, "Sync problems", lists quarantined events. A provisional competitor's desk values stay until the register supplies a non-null value for that field.

## 7. Tablet side

```sql
event_log(seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT UNIQUE, type TEXT, v INTEGER, at TEXT, payload TEXT)
sync_state(id = 1, stream_id, stream_base, acked_seq, epoch, core_cursor, bulk_cursor, last_ok_at, last_error)
```

Mirrored tables: `events`, `courses`, `competition_groups`, `payment_groups`, `group_members`, `map_preferences`, `reserved_codes`, `info_pages`, `competitors`, `corrections`, `registrations`. Each has a `gen` column for mark-and-sweep. The locally writable ones (`registrations`, `corrections`, `group_members`, `reserved_codes`, `competitors`) also have `pending_seq`. Registrations have no foreign keys to mirrored tables. SQLite runs in WAL mode with `synchronous = FULL`, so a commit is on disk before the UI shows "saved".

Saving a registration is one transaction (`:m` and `:r` are the `seq` values the log inserts return):

```sql
BEGIN IMMEDIATE;
-- only if staff added the person to a group in this dialog:
INSERT INTO event_log(id, type, v, at, payload) VALUES (?, 'group.member_added', 1, ?, ?) RETURNING seq;   -- :m
INSERT OR IGNORE INTO group_members(group_id, competitor_id, pending_seq) VALUES (?, ?, :m);
-- always:
INSERT INTO event_log(id, type, v, at, payload) VALUES (?, 'registration.saved', 1, ?, ?) RETURNING seq;   -- :r
INSERT INTO registrations(event_id, competitor_id, course_id, competition_group_id, price_cents, paid_cents,
                          payment_method, paying_group_id, cancelled, first_at, updated_at, pending_seq)
VALUES (?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?, :r)
ON CONFLICT(event_id, competitor_id) DO UPDATE SET course_id = excluded.course_id,
  competition_group_id = excluded.competition_group_id, price_cents = excluded.price_cents,
  paid_cents = excluded.paid_cents, payment_method = excluded.payment_method,
  paying_group_id = excluded.paying_group_id, cancelled = 0, updated_at = excluded.updated_at,
  pending_seq = excluded.pending_seq;
COMMIT;
```

After the commit the code does a non-blocking `try_send(Trigger::LocalWrite)`. The pending count is `MAX(seq) - acked_seq`. One `apply(event)` function serves both live saves and rebuilding local projections from the log.

## 8. Sync scheduling

One sync thread with its own SQLite connection runs two tasks.

**Uploader**

| State | Leaves on | Goes to |
|---|---|---|
| Idle | Local write (300 ms debounce), 30 s tick, manual, start-up | Sending |
| Sending | 200, more pending | Sending |
| Sending | 200, nothing pending | Idle |
| Sending | Network error, 5xx, timeout | Backoff: 2 s doubling to 60 s, ±20% jitter |
| Backoff | Timer, manual, or a new local write (at most one attempt per 2 s) | Sending |
| Sending | 401 / 426 | Needs pairing / Needs update (left only by user action) |

The batch starts at 50 events, halves on a timeout down to 1 and doubles on success up to 200. With a permanent connection a registration reaches the portal about half a second after the save. The empty upload every 30 seconds is the heartbeat, and it also discovers server restores and new feed data.

**Puller.** It has no timer and no backoff of its own. It runs after a successful upload response whose `feedHead` is ahead of a cursor, or on manual sync. It pulls core, then bulk; does not start a page while events are pending; and stops at the first failure. The uploader owns reconnection.

"Connectivity regained" is detected by the backoff probe (at most 60 seconds, about 300 bytes) rather than an operating-system network API. Nothing runs when the app is closed; start-up triggers an immediate upload.

**Status** is a snapshot the UI reads on repaint: `link (online, offline, syncing)`, `pending`, `lastSyncedAt`, `lastError {code, message, detail}`, `bootstrap {done, total}`, `blocker (none, needsPairing, needsUpdate, clockSkew)`. After each applied page the puller emits `DataChanged {collections}`, so the UI refreshes only what changed.

**Why the UI never waits.** All network I/O is on the sync thread. The UI reaches it only through `try_send` on a bounded channel and the status snapshot. WAL lets the UI read during sync writes, and a sync write transaction is at most one page. No code path from Save reaches the network.

## 9. Keeping Rust and TypeScript in step

Recommendation: **hand-written serde structs and zod schemas, tied together by shared golden fixtures.**

- `protocol/fixtures/valid/*.json` and `invalid/*.json`: one file per event type, message and feed body, including edge shapes (null course, tombstone, fork error).
- The Rust test deserialises each valid fixture, serialises it again and asserts JSON equality. The TypeScript test asserts that `schema.strict().parse(fixture)` deep-equals the fixture. Both assert that invalid fixtures fail. Both run in CI.
- Conventions that keep this cheap: camelCase; absent values are `null`, never omitted; integers only, no floats; timestamps in RFC 3339 UTC.
- Readers ignore unknown fields and skip unknown feed collections. A tablet migration that adds a collection resets that lane's cursor to 0.

Why not generation (`schemars` to JSON Schema to zod, `ts-rs`, `typeshare`): the surface is 5 event types, 3 endpoints and 11 bodies. A generator adds a toolchain across two ecosystems and still does not give zod the right integer and null semantics. Fixtures test the actual bytes, where mismatches happen, and double as protocol documentation.

## 10. Edge cases

| Case | Behaviour |
|---|---|
| Portal renames an event, course or group | References are IDs. The name reaches the tablet within 30 seconds when online. |
| Portal deletes one that has registrations | The portal archives it (`deleted_at`) and writes a feed tombstone; it never hard-deletes what a stored event refers to. The tablet hides the row and keeps the name for display. Offline registrations still upload and apply. |
| Tablet clock is wrong | Ordering never uses `at`. The server stores `clock_offset_ms` (server time minus `sentAt`) per batch, so the portal can show corrected times. The tablet warns above 5 minutes, because its "today" check depends on the clock. |
| Very long offline | The log is never pruned and uploads in batches. The feed catches up through the normal path, deletes included. |
| Token revoked | "Needs pairing". The app keeps working and logging; after re-pairing the same stream resumes. |
| Protocol mismatch after an update | "Needs update". Logging continues. Afterwards the same events upload and are upcast by `v`. |
| A feed row the tablet cannot parse | Logged and skipped; the cursor advances; a warning shows. |
| Reinstall | The installer must leave the data directory; then the stream continues. If the database is gone, a new stream starts and history returns through the feed. |

## 11. Left out, conflicts, trade-offs

**Deliberately left out**: multi-tablet conflict resolution (last arrival wins is the whole policy); push over WebSocket or SSE; a background service; token rotation, mutual TLS, request signing, hash chains; binary encodings; pruning the tablet log; event-sourcing the portal's own admin actions (the portal stays CRUD and writes the feed); a prebuilt directory snapshot file. Also left out is automatic recovery when a tablet restore and a server restore both happen. "Export log to file, import in the portal" would cover that, and a tablet that can never get online, cheaply, because ingest is idempotent.

**Conflicts in the requirements**

1. "No data may ever be lost" against one device holding unsynced data: a tablet destroyed before it syncs loses that data. No protocol fixes this; only a second local copy does.
2. "Old data is archived, no migration" against "auto group = everyone ever registered" and compensation counts: both restart empty. Accept that, or seed the event store once with historical `registration.saved` events in a `legacy` stream.
3. The owner was not certain that corrections should override the source at later events. Here it is one switch: whether open corrections are fed to tablets.
4. Compensation limits are checked against the tablet's own unsynced work, but a second tablet's unsynced work is invisible. Consistent with "one tablet", and no worse than today.

**Three trade-offs**

| Trade-off | Recommendation |
|---|---|
| State-carrying events on a natural key, against fine-grained deltas with merge rules | State-carrying. Events of about 300 bytes buy idempotent apply, trivial projections and no ordering hazards. A concurrent edit of one registration on two tablets loses to the later arrival but stays in history. |
| One feed table with commit-ordered versions, against per-table version columns or snapshot-xmin readers | The feed table. One cursor, one query, one code path for bootstrap, delta and delete. The cost: serialised feed writers, a `feedPut` call in every portal mutation, and a hash-based consistency check to catch a forgotten call. |
| Store first and quarantine, against validating events at the door | Store first. A paid registration can never be blocked by a bug or a deleted course. The cost is a "Sync problems" list that someone must read. |

Not verified: nothing was prototyped. Page sizes, gzip ratios and write-transaction times are estimates to measure on the tablet. Whether Next.js gzips route-handler responses in the Docker build must be checked; otherwise gzip in the handler or at the reverse proxy.
