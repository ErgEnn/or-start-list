# OR Start List rewrite — design

Branch `rewrite`. Inputs: the brief in `docs/rewrite-brief/` and eight design reports in `docs/rewrite/research/`. This file records what was decided. Where a research report disagrees with this file or with `protocol.md`, this file and `protocol.md` win (section 8 lists the differences).

## 1. What is being built

| Part | Decision |
|---|---|
| Portal | Same framework (Next.js, Ant Design, PostgreSQL, Docker), same pages and look. New schema, real migrations, new device communication, a corrections page. |
| Tablet app | New native Rust app. One exe, one process. All data in memory for the UI, all facts in a local SQLite log. |
| Communication | Event-sourced upload plus a revision-numbered download, as two separate requests. Contract in `protocol.md`. |
| Old code | `apps/desktop` (Tauri), `packages/shared`, `packages/eol-import` are removed on this branch. No data migration. The first start of the new portal on the old database moves the old tables, unchanged, into the schema `old_portal` and starts the new schema empty; admin users are carried over (section 4). |

The three requirements that shape everything:

1. **The tablet works completely on its own.** Every save is committed locally before the screen says "saved". Nothing on the save path touches the network.
2. **A missing or slow connection never makes the app hang.** The UI thread does no disk or network work at all.
3. **Sync runs only while the app is running**, whenever the portal is reachable: each registration right after it is saved, or later, in order, when the connection returns.

## 2. Repository layout

```
Cargo.toml                 workspace: crates/*, apps/tablet
crates/or-core             pure rules and in-memory model. No disk, network, clock or threads.
crates/or-store            SQLite: event log, mirrored tables, the store thread, journal file
crates/or-sync             wire types, HTTP client, the sync thread
crates/or-si               SPORTident Reader BT over Bluetooth LE
apps/tablet                the exe: window, screens, on-screen keyboard, strings
apps/portal                Next.js portal
protocol/fixtures          example messages, parsed by both Rust and portal tests
docs/rewrite               this design, the protocol, the research reports
```

## 3. Tablet app

Detail: `research/07-tablet-architecture.md` (threads, model, search, SQLite schema, startup) and `research/05-failure-modes.md` (what can go wrong).

### 3.1 Threads

| Thread | Owns | May block on |
|---|---|---|
| UI | the in-memory model, the open registration draft | nothing |
| Store | the only read-write SQLite connection, the journal file | its command channel, disk |
| Sync | the HTTP client, a read-only SQLite connection | the network, always with timeouts |
| SI | the Bluetooth connection to the Reader BT | waits for card notifications |

Threads talk through channels. No lock is shared with the UI thread.

### 3.2 Saving a registration

1. Staff tap Save. The core validates the draft, prices it once and returns the events to record.
2. The UI sends them to the store thread and shows "saving".
3. The store thread, in one SQLite transaction (`journal_mode=WAL`, `synchronous=FULL`): appends the events to the log, applies them to the local tables, commits.
4. It appends the same events to `journal.jsonl` and flushes that file. This is a second copy in case the database file is damaged.
5. Only now does it tell the UI "saved". The UI applies the same changes to its in-memory model and closes the panel.
6. It wakes the sync thread, which uploads if the portal is reachable. If not, the events wait.

If step 3 fails (disk full, for example) the panel stays open with a clear "NOT SAVED" message.

If only step 4 fails (the journal file is locked, say), the registration is in the database and counts as saved. The app shows a warning that the second copy is not being written, and the missed lines are written with the next save or at the next start.

### 3.3 Local files

In `{local app data}/or-start-list/`:

| File | Purpose |
|---|---|
| `app.lock` | Held while the app runs. A second copy of the app exits. |
| `tablet.sqlite` (+ `-wal`, `-shm`) | Event log, settings, sync cursors, mirrored portal data |
| `journal.jsonl` | One line per local event, append-only. On start, events found here but missing from the database are put back. |
| `backup/` | A copy of the database taken before each schema upgrade |
| `log/app.log` | Diagnostics, size-limited |

- The event log is append-only: triggers reject `UPDATE` and `DELETE`. `seq` is assigned as highest + 1 inside the save transaction, so it has no gaps and is never reused.
- Every other table can be dropped and rebuilt: from the log, or by downloading again.
- If the database fails its integrity check at start, it is moved aside and rebuilt from the journal; the tablet then uploads everything again under a new stream and the portal recognises what it already has.
- The device token is kept in the database's settings table. `shortcut:` not in Windows Credential Manager; move it there if tablets start being shared or backed up off-device.

### 3.4 Search and lists

- All competitors (about 50,000) are held in memory. A search is a linear scan over pre-folded text: about 1 ms on a desktop CPU, so it runs on every keystroke with no debounce.
- The default list is precomputed. Clearing the search shows it on the next frame. This was the worst complaint about the old app.
- Text folding makes `oun` and `õun` both find Õunapuu. Sorting follows the Estonian alphabet (`… r s š z ž t u v w õ ä ö ü x y`).

### 3.5 Business rules

The rules are specified in `research/07-tablet-architecture.md` section 2 (eligibility E1–E6, pricing P1–P9, lists G1–G5, search S1–S6, map preference M1–M2, totals T1–T2, validation V1–V4) with 37 test vectors. They are implemented once, in `or-core`. The portal does not compute prices.

Decisions on the points that report left open:

- All the behaviour changes it lists (E4, P3, P5, S2, S4b, J5, T1) are adopted. Section 9 explains them for the owner.
- **M2:** a course from a map preference is preselected and locked, as today. The competition group stays editable.
- **V2 (wrong date):** handled in the UI as the UX report proposes: the app opens today's event by itself, asks once when staff pick an event that is not today, and then keeps the header amber. It does not ask at every save.
- A cancelled registration keeps its local row with a `cancelled` mark (it is not deleted), so a stale download cannot bring it back.
- **Vouchers replace the compensation limit** (owner's decision, added after the research reports). Rules P2, P4, P5 and G1 of the report are replaced by section 3.8 below.

### 3.6 Screens

**Changed after the owner's review and a user survey (2026-12-27); this overrides `research/06-ux.md` where they differ.** Registering a person is its own full screen: the list is not shown beside or behind it, and going back returns to the list as it was. The letter index is removed (nobody used it). Rows are not colour-coded; the payment group's name is shown on the row as a tag. Search is the dominant control. The look is plain Material, like the old app: white surfaces, near-black primary, a table with column headers.

Second round (same day): the group filters stay visible while searching and the search runs inside the selected group. Recent registrations are one compact strip under the list in both orientations (last 4, the last-2/3/4 totals, "Vaata kõiki"); there is no side column. The registration screen shows every field without scrolling at the default text size; where it must scroll it shows a permanent scrollbar and a "more below" cue. An SI card read while a registration is open shows nothing and waits on the SI button; a card with one owner opens that person, a card with several owners or none fills the search. Info pages are not used in practice and get no further work.

Third round (2026-12-27): a list row shows only the EOL code, last name, first name and the registered mark; a payment group is a coloured bar at the row's left edge. Name columns are sized once from the longest names in the directory and names wrap rather than being cut. Numbers use a monospaced font. Search ignores diacritics (s/š, z/ž, o/õ, a/ä, o/ö, u/ü), ranks exact prefix, then normalised prefix, then inside a name, then one typing error; matches are not highlighted. The keyboard has no Š/Ž keys; in landscape it has a numeric pad instead of the number row. The course grid adapts to many courses. A payment group can be assigned on the registration screen (a hand-picked group wins over the automatic one). The tablet shows nothing about vouchers. Settings, setup and info screens are seen about once a year and get no further work.

`research/06-ux.md` is the first design and is kept for its reasoning only: its docked panel, letter index, row colours and side column were dropped as described above. The current screens are the screenshots in `screens/`. The quick-jump rules (J1–J5) of `research/07-tablet-architecture.md` were removed with the letter index.

### 3.7 Keyboard

The app draws its own on-screen keyboard (Estonian letters, digits). It is the default because no custom-drawn app meets the conditions Windows uses to show its touch keyboard automatically (`research/03-windows-platform.md`). The Windows keyboard is an optional setting. Windows should be set to never show its keyboard automatically, so the two never stack.

### 3.8 Payment groups, vouchers and Stebby

The old app gave each group member an optional "compensation limit" and counted how many events the group had paid for. The owner found this finicky. It is replaced by vouchers.

**A voucher** is a single-use right for one competitor to have one payment group pay for them at one event.

| | Rule |
|---|---|
| Group kinds | A payment group either covers its members every time, or "works with vouchers" (a switch on the group). The third kind, "auto from registrations", is unchanged: no price effect, it only lists returning competitors. |
| Giving vouchers | In the portal, per competitor and group: give N, add one, remove an unused one. |
| Using one | When staff register a competitor with payment method "Muu", the app offers the group that gives the lowest price among the groups that cover the competitor. For a voucher group, "covers" means the competitor has a voucher left. Saving records which voucher was spent. |
| "Used" is never stored | A voucher is used while a registration that is not cancelled names it. Cancelling the registration, or changing how it is paid, frees the voucher by itself. The tablet works this out from the registrations it holds, so it is correct offline. |
| Price | The member's own price for that group if one is set, otherwise the group's price. |
| When vouchers run out | The competitor no longer gets the group's price, colour or place in the group's list, until an admin gives more. |
| At the desk without a voucher | Staff can still pick the group by hand. The registration is recorded as paid by that group *without a voucher*, and the portal lists these for an admin to settle. For a group that does not use vouchers, picking it by hand also adds the competitor as a member, as before. |

**Stebby** is a payment method: `Sula | Ülekanne | Võlg | Muu | Stebby`. It means the competitor paid through Stebby outside this system. The amount to collect is 0. The registration is marked Stebby so the list can be checked against Stebby's records later. Staff can choose it for anyone, because the Stebby data may be late or missing.

**Not built yet (owner's plan):** reading Stebby's site and giving each person who paid there a voucher for that event, which lapses when the event date passes. The voucher row would gain an optional event it is valid for; nothing else in the model changes.

## 4. Portal

Detail: `research/08-portal.md`. In short:

- One schema definition (`lib/db/schema.ts`), SQL migrations generated from it and **applied automatically at start-up**. No manual migration steps, ever.
- Money in integer cents. Soft deletes. Every table that tablets download has a `rev` column filled by a database trigger from one sequence.
- Device events are stored as received (append-only) and applied to ordinary tables (`registrations`, `competitor_corrections`, …) that the existing pages read.
- Devices pair with a one-time code and then use a long random token, stored hashed.
- New page: **Corrections**, listing what staff changed at the desk that the official register does not yet reflect.
- Payment-group members page: the compensation limit, its "+1" button and the "used" count are replaced by vouchers (give N, add one, remove an unused one, see which event used each).
- Info pages are stored as a validated Tiptap JSON document, not HTML.
- Removed: nine old sync endpoints, the rental-SI page, the unused per-event tables, the CORS-for-everyone middleware, the default `admin123` password.

**Upgrading from the old version.** Nothing has to be done by hand. At its first start on the old version's database the portal sees tables but no migration journal, renames the schema `public` to `old_portal` (the old data stays there as it was, readable with SQL), creates a new `public`, applies the migrations and copies the admin users over so they keep their passwords. To go back to the old version: `drop schema public cascade; drop schema drizzle cascade; alter schema old_portal rename to public;`. Take a database backup before the upgrade all the same.

## 5. Communication

`protocol.md` is the contract. `protocol/fixtures/*.json` are its examples and its tests.

## 6. Distribution

One unsigned exe. First install by hand (USB stick or "Run anyway"). After that the app can update itself from the portal, checking a signature against a key built into the app (`research/03-windows-platform.md`, part B). Smart App Control must be Off on the tablet. Self-update is **not built yet**.

## 7. Not in this version

| Left out | Why / when to add |
|---|---|
| More than one tablet per event | Owner decision. The protocol tolerates it (last arrival wins) but nothing is designed for it. |
| Rental SI cards | Owner decision: not in use. |
| Android build | No plan yet. The core crates are platform-neutral. |
| Self-update | Designed, not built. |
| "Export unsynced data to a file" | For a tablet that can never get online again. The journal file already holds the data; an import page in the portal is the missing half. |
| Placeholder event when the tablet has never received today's event | Needs an owner decision (section 10). |
| Stebby import (vouchers given automatically from Stebby's site, lapsing after the event) | Owner's plan for later. Stebby exists now as a payment method staff choose by hand. |
| Push from portal to tablet (WebSocket) | The tablet asks every 30 seconds; enough for this use. |

## 8. Where this differs from the research reports

| Report | Superseded by |
|---|---|
| 04: one `feed` table written by `feedPut()` | Per-table `rev` column filled by a trigger (report 08). Cannot be forgotten in a route handler. |
| 04: `stream_base` arithmetic after a fork | After `stream_forked` the tablet uploads its whole log under a new stream; the portal de-duplicates by event id. |
| 04: payload version `v`, RFC 3339 timestamps, method `group`, type `group.member_added`, token in Credential Manager | No `v`; millisecond integers; method `other`; `group.memberAdded`; token in the settings table. |
| 05: journal lines with CRC, `prevSeq` chain, daily backups, automatic CSV export, placeholder event | Journal lines are plain JSON (a torn line fails to parse and is dropped); `seq` is gapless by construction; the rest is not built. |
| 07: workspace under `apps/tablet/`; one `exchange` call; registrations deleted on cancel | Workspace at the repo root; separate `push`, `pull`, `pair`; cancelled rows are kept and marked. |
| 08: endpoints `api/device/pair`, `api/sync/push`, `api/sync/pull`; idempotency by event id only; applying only if the tablet clock is newer; correction field `birth_date` | `/api/sync/v1/{pair,events,changes}`; per-stream `seq` plus event id (`protocol.md` 4.3); events apply in arrival order, the tablet clock is never compared; field `birth`. |
| 02: stay on Tauri | See section 11. |

## 9. Behaviour changes for the owner to confirm

Each is a deliberate difference from the old app. Each is a few lines to flip.

1. **Search matches the start of any word**, not only the start of the whole field. `liis` finds "Mari-Liis".
2. **Search finds names beginning with Õ Ä Ö Ü Š Ž.** In the old app it could not (a bug).
3. **Who pays is the group with the lowest price.** The old app charged the lowest price but could name a different group as payer when a person was in several.
4. **Vouchers replace the compensation limit**, as the owner asked (section 3.8). Two details were decided here and are easy to change: "works with vouchers" is a switch on the whole group, not per member; and when staff pick a voucher group by hand for someone without a voucher, the person is *not* added to the group, the registration is only marked for an admin.
5. **A person with no birth year gets the open (no age limit) groups first**, not the youngest class.
6. **Reopening a registered person keeps their competition group.** The old app reset it to the first eligible one.
7. **Names starting with É and similar are reachable from the letter bar**, under E.
8. **The recent list puts the most recently changed registration first.**
9. **A map-preference course is locked (as before), but the competition group can still be changed.**
10. **The wrong-date warning is asked once, when the event is picked**, and then shown as an amber header, instead of at every save.
11. **Desk corrections to gender and birth date override the official register** on the tablet and in the portal until the register agrees or an admin dismisses the correction.
12. **Deleting an event in the portal no longer destroys anything.** The event and its courses are hidden; its registrations stay, and an event that has registrations can be restored from the events page.
13. **Payment group members and map preferences imported from a file are applied as a difference.** People left out of the file are removed from the group (with their unused vouchers); unchanged rows are not touched. For a voucher group the second column is the number of vouchers to give, and it is given *again* on every import of the same file.
14. **The register import removes people who have left the register** (hidden, not destroyed). A download that would remove more than a tenth of the directory is refused as broken.
15. **Info pages are stored as a structured document**, not HTML, and the editor lost code blocks, task lists, superscript and subscript. Old pages are not converted.
16. **The live count page keeps the last count when the server cannot be reached** (greyed) instead of showing 0, and shows when a tablet was last in contact.
17. **Course order is set in the portal** (up and down buttons) and the tablet shows courses in that order.

## 10. Open questions for the owner

1. **If the tablet has never received today's event** (created in the portal after the tablet's last sync), staff cannot register anyone for it. Should the app offer an "unplanned event" for that day, which an admin later attaches to the real one?
2. **Should a map-preference course stay locked?** The UX report suggests preselecting it but letting staff change it.
3. **Can one payment group mix "always covered" members and voucher members?** The design makes it one or the other per group. If you need both in one group today, say so.
4. **Does the portal run on HTTPS?** The tablet accepts plain HTTP but warns, because the device token would travel unencrypted.
5. **Voucher count in a member file: "give this many more" or "top up to this many"?** It is "give more" now, so importing the same file twice gives the vouchers twice.
6. **Should a Stebby or group-paid registration count as settled in the portal's registrations table?** The table marks every row where the amount paid differs from the price with "!", as before, so all of those rows carry the mark.
7. **Do the register's XML and CSV downloads list the same people?** The import assumes so. If the CSV lists people the XML does not, they are removed at each XML run until the CSV changes. Nobody has compared two real downloads.

## 11. UI toolkit

**egui / eframe 0.38.1**, version pinned. Detail: `research/01-rust-gui.md`.

- It is the only mature Rust toolkit that hands the app every finger's touch (id, phase, position). The in-app keyboard needs that for two-thumb typing. In a head-to-head test, overlapping taps typed "õšab" correctly on egui and "õšaa" on Slint.
- It has a virtualised list, touch scrolling with inertia, and an official headless test harness that renders screenshots on Linux, so screens can be checked without the tablet.
- Single exe, MIT/Apache licence.
- Cost: plain default look (the theme is written from scratch) and a breaking release every couple of months (hence the pin).

**The case for staying on Tauri** (`research/02-challenger.md`) is real: the old app's slowness came from how it used Tauri, not from Tauri. It was not chosen because a native single-process app removes a whole class of problems the owner has lived with for a year (the browser runtime updating itself, multi-process input routing, the page freezing while Rust works), and because with all data in memory and no IPC the UI code becomes simpler. Both routes end at an in-app keyboard. The Rust core, storage and sync crates do not depend on this choice; only `apps/tablet` does.

No toolkit, native or web, makes the Windows touch keyboard reliable. That is why the in-app keyboard is the default.

## 12. To check on the real tablet

Nothing in this rewrite has run on the tablet (section 13 lists what was checked elsewhere). Before the first event:

1. The app starts; the list appears within a second or two with the full directory loaded.
2. Typing on the in-app keyboard with two thumbs: no missed or doubled letters.
3. Search and clearing the search feel instant.
4. Save 20 registrations with Wi-Fi off. Turn Wi-Fi on: all 20 appear in the portal, once each.
5. Pull the power during a busy minute of saving. After restart every registration that showed "saved" is there.
6. Time a save: it should feel instant (the disk flush on this tablet's storage is unmeasured).
7. Rotate the tablet with the registration panel open, and with the keyboard open.
8. Windows settings: touch keyboard "Never", Smart App Control Off, a Defender exclusion for the app folder, no pending Windows Update on event day.
9. SI reader (SPORTident Reader BT, readout mode, not paired in Windows' Bluetooth settings): wake it with a card, check the SI chip in the app shows it connected, insert a card and check the person opens and the reader beeps. Leave it idle, then check it reconnects. None of this has run against a real reader.
10. Run `or-tablet.exe --bench`; it writes `bench.txt` into the data directory. Search should take a few milliseconds and a save to disk well under 50 ms.
11. Pair with the portal on the event's real network; check the first download finishes and the time it takes.

## 13. What has been checked, and how

Screenshots of the result are in `docs/rewrite/screens/`.

| What | How |
|---|---|
| Rules, local storage, sync client, SI codec, every tablet screen | `cargo test --workspace` (the screens are driven by simulated touches on a real store, off-screen); `cargo clippy` clean |
| Portal | `pnpm test` on the in-process PostgreSQL and on a real PostgreSQL 16; type-check clean |
| Portal container image | Built. Started on an empty PostgreSQL 16 (migrations and first admin by itself) and on a database with the old version's schema (old tables set aside, old admin signs in) |
| Portal pages | All 18 opened in a headless Chrome with seeded data: no errors, no failed requests. The voucher actions were clicked and checked in the database |
| Tablet sync client ↔ portal | The Rust client against the portal's own request handlers (`OR_E2E=1 pnpm test e2e`), and against the running container image |
| Whole system | `apps/tablet/tests/portal_e2e.rs`: the app's own screens type the address and code, pair with the running portal, download, open a person who holds a voucher, save, upload. The portal then showed that registration with the voucher attached |
| Windows build | Cross-compiled with the GNU toolchain; `--bench` ran under Wine and created the data directory, database, journal and lock file |
| The real program | The Linux release build started in a headless display: first-run screen, log file, a second instance refused |

Not checked anywhere: the app on Windows with its screens (only `--bench` under Wine), the MSVC build and the GitHub Actions workflow (never run), a SportIdent station, the register import against real downloads, touch on real hardware.
