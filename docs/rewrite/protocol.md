# Sync protocol v1 (tablet ↔ portal)

This is the contract between the tablet app (`crates/or-sync`) and the portal (`apps/portal/app/api/sync/v1`). The JSON files in `protocol/fixtures/` are part of it: the Rust tests and the portal tests both parse them, so the two sides cannot drift apart unnoticed.

Background and the reasoning behind each choice: `research/04-sync-protocol.md`, `research/05-failure-modes.md`, `research/08-portal.md`. Where those reports disagree with this file, this file wins.

## 1. Rules

1. **The tablet's truth is its local append-only event log.** A save commits locally first. Nothing on the save path touches the network.
2. **Upload and download are separate requests.** A small upload never waits behind a large download.
3. **Events carry full state.** Applying one is an upsert, so repeats are harmless.
4. **The server never refuses an event because of what it says.** It stores the event, acknowledges it, then tries to apply it. An event it cannot apply is flagged for an admin; it never blocks the events after it.
5. **The acknowledgement is the server's own stored position**, sent in every upload response. The tablet takes it as given, even if it is lower than before.
6. **The tablet never deletes events from its log.**

## 2. Conventions

- JSON, UTF-8, camelCase. Absent values are `null`, never omitted. Readers ignore unknown fields.
- Money is integer cents. Counts and sequence numbers are integers. No floats anywhere.
- Instants are integer milliseconds since the Unix epoch, UTC (`…Ms`). They are for display. Ordering never uses them.
- Calendar dates are `YYYY-MM-DD`. A birth value is `YYYY-MM-DD`, or `YYYY` when only the year is known.
- Ids created by the portal are UUID strings. A competitor's id is their EOL code (a string).
- Gender is `"male"`, `"female"` or `null`. Payment method is `"cash"`, `"debt"`, `"transfer"`, `"other"` or `"stebby"`.
- All endpoints are under `/api/sync/v1`. All but `pair` need `Authorization: Bearer <token>`.
- Responses may be gzip-compressed (`Accept-Encoding: gzip`).
- No CORS headers. The tablet is not a browser.

## 3. Pairing

An admin creates a device in the portal and gets a one-time pairing code: 8 characters from `0123456789ABCDEFGHJKMNPQRSTVWXYZ`, valid 15 minutes, shown as `K7QM-2XPD`. The tablet sends it without the dash, upper-cased.

```
POST /api/sync/v1/pair
```

Request: `fixtures/pair.request.json`. Response `200`: `fixtures/pair.response.json`.

- `token` is `ord_` followed by 43 base64url characters (256 random bits). The portal stores only its SHA-256.
- A wrong, used or expired code gives `400` with code `pairing_invalid`. The answer is the same in all three cases. Attempts are rate-limited per address.
- Pairing again gives the device a new token and makes the old one invalid.

## 4. Upload: `POST /api/sync/v1/events`

Request: `fixtures/push.request.json`. Response `200`: `fixtures/push.response.json`.

The request is also the heartbeat: `app`, `pending` and `lastError` update the device's row in the portal. An upload with an empty `events` list is valid and is what the tablet sends when idle.

Limits: at most 200 events and 256 KiB per request (`413 batch_too_large` otherwise; the tablet halves its batch).

### 4.1 Event envelope

```json
{"id": "<uuid v7>", "seq": 42, "atMs": 1797664443120, "type": "registration.saved", "payload": {}}
```

- `id` is minted on the tablet and never changes. It identifies the fact.
- `seq` is the event's position in the tablet's log: 1, 2, 3 … with no gaps.
- The same envelope is stored in the tablet's log, sent on the wire and stored by the portal.

### 4.2 Event types

| `type` | Payload | Meaning |
|---|---|---|
| `registration.saved` | `eventId`, `competitorId`, `courseId` (`null` = undecided), `competitionGroupId`, `priceCents`, `paidCents`, `paymentMethod`, `payingGroupId`, `voucherId` | The registration of this competitor at this event now has exactly this state. Creates it, changes it, or brings back a cancelled one. |
| `registration.cancelled` | `eventId`, `competitorId` | The registration is cancelled. |
| `competitor.added` | `competitorId`, `birthYear`, `gender`, `reserved` | A person not in the directory was added at the desk under this EOL code. `reserved` says the code came from the reserved list. |
| `competitor.corrected` | `competitorId`, `gender`, `birth` | Staff corrected the directory's data. A `null` field was not corrected. |
| `group.memberAdded` | `paymentGroupId`, `competitorId` | Staff added the competitor to a payment group at the desk. |

- A registration is identified by `(eventId, competitorId)`. There is at most one per competitor per event.
- `priceCents` is the full price of the competition group. `paidCents` is what was collected at the desk. Both are recorded as shown on screen when Save was tapped. **The portal never recomputes them.**
- `payingGroupId` is set only when `paymentMethod` is `"other"` and a payment group covers the competitor.
- `voucherId` is set only when that payment spends one of the competitor's vouchers (section 5.3). A group that works with vouchers can also be named with `voucherId: null`: staff accepted the competitor's word at the desk, and an admin settles it later.
- `"stebby"` means the competitor paid through Stebby, outside this system. `paidCents` is then normally 0.
- One save may produce several events. They are appended in dependency order: `competitor.added`, `competitor.corrected`, `group.memberAdded`, `registration.saved`.

### 4.3 Streams, order and acknowledgement

`streamId` is a UUID the tablet mints when it creates its local database. It names one lifetime of that database. A tablet whose database was lost starts a new stream.

The portal keeps, per stream, every event it has received and the head `S` (the highest `seq` stored). It handles one upload in one transaction, with the stream locked, taking the events in the order sent:

| Incoming event | Action |
|---|---|
| `seq <= S`, same `id` as stored at that `seq` | Already have it. Skip. |
| `seq <= S`, different `id` | The tablet's history has forked. Store nothing from this request. Answer `409 stream_forked`. |
| `seq == S + 1` | Store it. `S` becomes `seq`. |
| `seq > S + 1` | Gap. Stop; ignore the rest. If this is the first event of the request, the portal has lost events it once acknowledged (it was restored from a backup): rotate `epoch` (section 5.4). |

The response's `ackedSeq` is `S` after this.

An event whose `id` the portal already holds in another stream is stored in this stream too, but it is not applied a second time. Across streams, events are applied in the order they arrive.

The tablet:

- sends events from `ackedSeq + 1` upwards, in order, and always sends `headSeq` (its highest local `seq`, 0 if none);
- after a `200`, sets `ackedSeq = min(response.ackedSeq, headSeq)`;
- after `409 stream_forked`, mints a new `streamId`, sets `ackedSeq = 0` and uploads its whole log again. The portal recognises the events it already has by `id`.

What this gives:

| Failure | Outcome |
|---|---|
| Response lost, request repeated | Events are skipped as already stored; the acknowledgement is repeated. |
| Tablet reinstalled, database gone | New stream. Earlier registrations come back through the download. |
| Tablet restored from an older copy | The portal sees a different `id` at a known `seq` and answers `stream_forked`. The tablet re-uploads under a new stream. Nothing is dropped. |
| Portal restored from an older backup | `ackedSeq` comes back lower. The tablet uploads the missing events again. |

### 4.4 Applying events (portal)

Events are applied in the same transaction that stores them, before the response is sent. So once the tablet holds an acknowledgement for `seq` N, every row it downloads afterwards already reflects events 1 to N.

**Applying an event always gives every row it addresses a new `rev`, even when nothing in the row changed.** The tablet holds back downloaded rows while its own event for that row is unacknowledged (section 5.4); the new `rev` is what makes the portal's version of the row reach the tablet afterwards. For the same reason `competitor.added` and `competitor.corrected` always leave a correction row for each field they carry: one that equals the official value is stored as resolved, so the tablet receives its `del` and drops its local overlay.

Each stored event is applied inside its own savepoint. If applying fails, the event stays stored and acknowledged and is marked `failed` with the reason, for the "Sync problems" list in the portal.

| Event | Effect |
|---|---|
| `registration.saved` | Upsert the registration; clear its cancelled mark. An unknown competitor gets a bare directory row first. An unknown or deleted event, course, group or voucher is stored as sent, and so is a voucher that another registration already names; the portal shows these to an admin. |
| `registration.cancelled` | Mark the registration cancelled. Keep the row. |
| `competitor.added` | If the code is not in the directory: create a bare row (no name), and record the desk's gender and birth year as open corrections. If the code is in the directory: leave the official data; record corrections only where the desk's values differ. If the code is a reserved code: mark it claimed. |
| `competitor.corrected` | Upsert an open correction for each non-null field. A correction that equals the official value is stored as resolved. |
| `group.memberAdded` | Add the member (or bring back a removed one). Skip if the group is deleted, is an "auto" group, or works with vouchers. |

## 5. Download: `GET /api/sync/v1/changes`

```
GET /api/sync/v1/changes?lane=core&since=0&limit=1000
```

Responses: `fixtures/changes.core.json`, `fixtures/changes.registrations.json`, `fixtures/changes.directory.json`.

### 5.1 Lanes and cursors

Everything the portal owns or derives reaches the tablet as rows. Every row has a revision number `rev`, taken from one portal-wide counter each time the row changes. The tablet keeps one cursor per lane and asks for rows with `rev > since`, lowest first.

| Lane | Collections | Why separate |
|---|---|---|
| `core` | `event`, `course`, `competitionGroup`, `paymentGroup`, `groupMember`, `voucher`, `mapPreference`, `reservedCode`, `infoPage`, `correction` | Small. A tablet can register people as soon as it has this. |
| `registrations` | `registration` (all events) | Grows with every event. Needed to count used compensation and to know who has competed before. |
| `directory` | `competitor` | About 50,000 rows. |

- `limit` is 1 to 5000 (default 1000). The tablet starts at 1000, halves it after a timeout (down to 100) and doubles it after a page that took under 5 seconds (up to 5000).
- `next` is the `rev` of the last row returned, or `since` if there were none. It is the tablet's new cursor.
- `more` says another page exists. `remaining` counts the rows after this page, for a progress bar.
- The first download is the same request with `since=0`. Rows deleted before the tablet ever saw them may be left out when `since=0`.
- The tablet stores a page and its new cursor in one local transaction. An interrupted download loses at most one page.

**Portal requirement.** A reader that has seen revision `v` must have seen every lower revision. So: (a) every transaction that changes a downloaded table holds one portal-wide lock (`pg_advisory_xact_lock`) from before its first revision is assigned until it commits; (b) one page is read from one database snapshot.

### 5.2 Rows

```json
{"c": "course", "rev": 88231, "del": false, "body": {}}
```

`del: true` means the row no longer exists. The body is still sent, so the tablet reads the key from it.

| `c` | Key | Body fields |
|---|---|---|
| `event` | `id` | `id`, `name`, `date` |
| `course` | `id` | `id`, `eventId`, `name`, `lengthM`, `points`, `sortOrder` |
| `competitionGroup` | `id` | `id`, `name`, `gender`, `minBirthYear`, `maxBirthYear`, `priceCents` |
| `paymentGroup` | `id` | `id`, `name`, `color` (`"#RRGGBB"` or `null`), `priceOverrideCents`, `sortOrder`, `autoFromRegistrations`, `usesVouchers` |
| `groupMember` | `paymentGroupId` + `competitorId` | `paymentGroupId`, `competitorId`, `priceOverrideCents` |
| `voucher` | `id` | `id`, `paymentGroupId`, `competitorId` |
| `mapPreference` | `competitorId` | `competitorId`, `courseName`, `waterproofMap` |
| `reservedCode` | `code` | `code`, `claimed` |
| `infoPage` | `id` | `id`, `title`, `sortOrder`, `doc` (a Tiptap JSON document) |
| `correction` | `competitorId` + `field` | `competitorId`, `field` (`"gender"` or `"birth"`), `value` |
| `registration` | `eventId` + `competitorId` | the fields of `registration.saved`, plus `cancelled`, `changedAtMs` |
| `competitor` | `id` | `id`, `firstName`, `lastName`, `gender`, `birth`, `club`, `siCards` (array of strings), `provisional` |

- `competitor` carries the **official** values. Desk corrections come separately as `correction` rows. The value shown on the tablet is the open correction if there is one, otherwise the official value. A correction row is deleted (`del: true`) once the register agrees with it or an admin dismisses it.
- `provisional: true` marks a competitor added at a desk whom the register does not have yet.
- A tablet skips a collection it does not know, and a row it cannot parse, and still moves its cursor.

### 5.3 Payment groups and vouchers

A payment group covers a competitor in one of two ways, chosen per group by `usesVouchers`:

- `usesVouchers: false`: every member (`groupMember` row) is covered at every event.
- `usesVouchers: true`: a competitor is covered once for each voucher they hold for that group. A voucher is single-use.

**Nobody stores a "used" flag.** A voucher is used while a registration that is not cancelled names it in `voucherId`. Cancelling that registration, or changing how it is paid, frees the voucher. Both sides work this out from the registrations they hold, so the tablet is right offline, including for registrations it has not uploaded yet.

- An admin gives and removes vouchers in the portal. Removing an unused voucher sends its row with `del: true`.
- The price a voucher gives is the member's `priceOverrideCents` if there is a `groupMember` row with one, otherwise the group's.
- When a registration is edited, it keeps the voucher it already names.
- The "auto" group (`autoFromRegistrations`) has no members and no vouchers: it contains everyone who has a registration at any event.

### 5.4 What the tablet must not let a download do

- **A download never touches the event log.**
- **A stale row never overwrites newer local work.** Rows the tablet can also write (`registration`, `correction`, `groupMember`, `reservedCode`) remember the `seq` of the local event that last wrote them. A downloaded row replaces such a row only if that `seq <= ackedSeq`. Once the local event is uploaded, the portal's row is at least as new, and it arrives again with a higher `rev`.
- **`epoch`.** Every response carries the portal's `epoch` (a UUID). If it differs from the one the tablet stored, the portal's data was reset: the tablet sets all three cursors to 0 and downloads again. While doing so it keeps its existing rows and, when a lane has been fully downloaded again, deletes the rows that did not come back. The app stays usable throughout. The portal rotates `epoch` when a tablet presents a cursor higher than the portal's newest revision, and in the gap case of section 4.3.

## 6. Errors

Any non-2xx answer has this body (`fixtures/error.json`):

```json
{"error": {"code": "unauthorized", "message": "Unknown or revoked device token"}}
```

| HTTP | `code` | Tablet reaction |
|---|---|---|
| 400 | `bad_request` | A bug. Show the message. Retry at the slowest back-off. |
| 400 | `pairing_invalid` | Show "wrong or expired code". |
| 401 | `unauthorized` | Status "needs pairing". Stop syncing. Keep working and saving. |
| 409 | `stream_forked` | New stream, upload everything again (section 4.3). |
| 413 | `batch_too_large` | Halve the batch and retry. |
| 426 | `upgrade_required` | Status "needs update". Stop syncing. Keep working and saving. |
| 429 | `rate_limited` | Wait for `Retry-After`. |
| 5xx, timeout, no network, a body that is not the expected JSON | | Offline. Back off. Change nothing locally. |

A `200` whose body does not parse as the expected response (a captive Wi-Fi login page, a proxy) counts as offline.

## 7. When the tablet syncs

Sync runs only while the app is running. One sync thread; one request at a time; the UI never waits for it.

- **Triggers:** app start; 300 ms after a local save; every 30 seconds while idle; the "Sync now" button.
- **Order:** upload first. Then, for each lane whose `heads` value in the upload response differs from the tablet's cursor, download pages: `core`, then `registrations`, then `directory`. Before each page, upload again if anything is waiting. A cursor *above* the head is presented too, so the portal can answer with a new `epoch` (5.4). Once after every app start and every feed reset each lane is read to its end even when it is not behind, so that an empty lane completes.
- **Upload batch:** starts at 50 events, halves after a timeout (down to 1), doubles after a success (up to 200).
- **Failure:** wait 2, 4, 8 … up to 60 seconds between attempts. A local save or "Sync now" retries at once (but not more than once per 2 seconds).
- **Timeouts:** name lookup 5 s, connect 10 s, sending 10 s, waiting for the response 20 s, reading the body 30 s, 60 s overall. Never without a timeout. A response larger than 8 MiB is dropped and counts as a timeout.
- **Stopped states:** after `401` or `426` the tablet makes no attempts on its own; "Sync now" makes exactly one. `429` waits for `Retry-After` (whole seconds, at most 300). A status without the matching error body (a proxy's page) counts as no connection.
- **Pairing again** sets the acknowledged position to 0: the whole log is offered to the portal the tablet is now paired with, which skips what it already holds.

With a steady connection a registration reaches the portal well under a second after it is saved. Without one, registrations wait in the local log and upload, in order, when the connection returns.
