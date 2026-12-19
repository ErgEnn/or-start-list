# 07 — Tablet app internal architecture (Rust)

Scope: everything inside the tablet app except the GUI toolkit and the wire protocol. Those are reached through two seams only: a `Waker` closure (wake the UI loop) and a `Portal` trait (upload events, pull a page). Names and wire shapes follow `04-sync-protocol.md`, which I read after drafting; section 10 lists what still differs.

## 0. Decisions

1. **The UI thread owns the whole in-memory model.** No locks; other threads send messages.
2. **One store thread owns the only read-write SQLite connection.** The UI never touches disk. A save is shown as saved only after its durable commit is acknowledged.
3. **Search is a linear scan over a folded byte arena; the default list is a precomputed slice.** Nothing to keep in sync. Measured on synthetic data (Ryzen 7 5800X, release): 0.6–1.0 ms per query at 50k, 2.1–4.7 ms at 200k. Returning to the default list costs nothing.
4. **One pure function turns a local event into row changes.** SQLite and the model consume the same `Change` values.
5. **Pricing and eligibility exist once, in `or-core`.** The dialog is a pure `Draft` there; the GUI renders it.

Verified while writing: a search/sort/load prototype (`/tmp/claude-1000/s/610303278926/scratchpad/arch07-bench/src/main.rs`), crate versions, `File::try_lock`, and the SQLite search bug in 2.7.

## 1. Workspace

A root workspace (`Cargo.toml` with `members = ["crates/*"]`, edition 2024) and `crates/or-core` already exist in the working tree, made by another session at 14:20 today. This layout fits it.

```
crates/or-core    pure: domain, text (fold, collation), eligibility, pricing, Draft,
                  LocalEvent, project(), Model, search, views
                  deps: serde, jiff (civil dates only)
crates/or-store   schema, migrations, load -> Model, append, write Changes, store thread
                  deps: or-core, rusqlite, uuid
crates/or-sync    wire DTOs, Portal trait + ureq impl, sync thread
                  deps: or-core, or-store, ureq, serde_json
crates/or-si      SportIdent codec (pure) + serial thread + examples/si_dump.rs
                  deps: serialport
crates/or-tablet  the exe: GUI, wiring, strings, log, lock file
                  deps: all four, jiff (time zone), dirs, log
```

`or-core` does no I/O, reads no clock and makes no ids; `today` and `now_ms` are parameters. `or-si` is its own crate only so the hardware dump tool can run without the GUI.

## 2. Business rules

"Today" means the current code. Group **display order** is `sort_order DESC, name, id`.

### 2.1 Competition-group eligibility

| | Rust `database.rs` | TypeScript dialogs (what staff see) |
|---|---|---|
| Gender unknown | gendered groups excluded, unless nothing is left | never excludes |
| Birth year unknown | only groups with no year bounds | never excludes |
| Order | `max_year` asc (null last), name | `min_year` desc (null last), `max_year` asc (null last) |
| Default | registration's group if eligible, else saved selection, else first | always the first, re-set every time the dialog opens |

Keep:

- **E1** Birth year comes from the effective birth date (desk correction over directory).
- **E2** A group is out only when a known attribute contradicts it: gender known, group gender set, they differ; or year known and outside `[min_year, max_year]`, inclusive. (TS rule.)
- **E3** Order: `min_year` desc nulls last, `max_year` asc nulls last, name. (TS order plus Rust's name tie-break; identical to both for groups bounded on one side.)
- **E4** *(new)* With the birth year unknown, groups without year bounds sort first. Otherwise the default is the youngest class.
- **E5** Default = the existing registration's group if still eligible, else the first. (Rust rule. Today the dialog falls back to the first group every time it opens. The saved-selection table is dropped.)
- **E6** The new-competitor form uses the same function.

### 2.2 Price, payer, compensation

- **P1** `full` = price of the selected competition group. Unknown group: no quote, save refused.
- **P2** Payer candidates = non-auto payment groups where the competitor is a member within the limit. Candidate price = member override, else group override, else `full`; capped at `full`. The member override wins inside a group even when higher.
- **P3** Payer = lowest candidate, ties by display order; `compensated` = its price. No candidate: no payer, `compensated = full`. (Today the price is the lowest across groups but the tag is the first manual group in display order. Same result when the person is in one manual group.)
- **P4** With no candidate and method "other", staff may pick a non-auto group. It pays at its group override (else `full`) and the save also adds the membership. (Today auto groups are offered too.)
- **P5** Within limit: no limit, or `used < limit`, where `used` = distinct events **other than the one being edited** where this competitor's current registration names the group as payer. (Today the portal's count includes the current event once synced. Editing a registration that used the last allowed event then saves it without its group tag.)
- **P6** Default paid: `compensated` for method "other", `full` otherwise. A custom amount >= 0 is allowed.
- **P7** Default method: the existing registration's; else "other" if P3 found a payer; else cash. Offered: cash, debt, transfer, other.
- **P8** A registration stores `full`, `paid`, `method`, `payer`; `payer` only with method "other". (Today `price_cents` holds the compensated price whatever the method.)
- **P9** Amounts are parsed from text to cents without floats. "," and "." accepted; empty, negative or more than two decimals is an error. (Today invalid input becomes 0.)

### 2.3 Lists, colour, search

- **G1** `in_group(c, g)`: auto group: c has any registration at any event. Otherwise: member and within limit.
- **G2** "All", no search = everyone in any group, plus everyone registered at the selected event.
- **G3** Group filter = `in_group`. A registered member whose limit is used up is not shown there.
- **G4** Row colour = first group in display order with a colour and `in_group`. Used in "All" (search included), not inside a group filter.
- **G5** Sort: last name, first name, EOL code, Estonian order. (Today byte order.)
- **S1** Tokens = split on non-alphanumerics, lowercase, fold. No tokens: list view.
- **S2** Every token must be a prefix of a **word** of EOL code, first name, last name, club or any SI card. (Today a prefix of the whole field.)
- **S3** "All" searches the whole directory; a group filter searches its own list.
- **S4** Rank: (a) EOL code starts with the first token, shortest EOL first, the rest after; (b) *(new)* field matched by the first token: last name, first name, SI card, club; (c) Estonian order.
- **S5** At most 500 rows, plus the total.

### 2.4 Quick jump, map preference, totals, save

- **J1** Letters `A…R S Š Z Ž T U V W Õ Ä Ö Ü X Y`; only initials present in the current list are shown.
- **J2** A letter scrolls to the first row in list order with that initial, highlights the prefix on all matching rows, and switches the bar to that letter's two-letter prefixes ("Aa") plus a close button. A prefix scrolls to its first row; tapping it again returns to the letter.
- **J3** Selection resets when the filter changes or the prefix leaves the list.
- **J4** *(new)* The initial is the collation letter, so "Égert" is under E. (Today unreachable.)
- **M1** Preselect the first course whose name equals the preference's course name, case-insensitive. An existing registration's course wins. A matched preference locks the course buttons.
- **M2** Today that lock also freezes the competition group. Recommend keeping the group editable.
- **T1** Recent = the selected event's registrations, most recently changed first. Totals = sum of `paid` over the first `min(n, len)` for n = 2, 3, 4.
- **V1** Save needs a competition group and a course (a real one or "?"). If the event date is not today in Europe/Tallinn, it needs explicit confirmation.
- **V2** New competitor: EOL code trimmed, non-empty. If it is already in the directory, register that person; otherwise create one with empty names. Then the normal save path. (Today this can leave two registrations for one person.)
- **V3** Selected event: kept while it exists, cleared when it disappears.

### 2.5 Test vectors

Groups are written `name gender min–max`.

| # | Input | Expected |
|---|---|---|
| 1 | sort `Open`, `M21 m 2000–2005`, `M20 m 2000–2004` | M20, M21, Open *(existing test)* |
| 2 | gender unknown, born 2004; `M21 m 2000–2005`, `N21 f 2000–2005` | M21, N21 *(existing test)* |
| 3 | as 2 plus `Open` | M21, N21, Open (Rust today: Open only) |
| 4 | female, 2004; `M21 m`, `N21 f 2000–2005`, `N20 f 2005–2008`, `Open` | N21, Open |
| 5 | female, N21; born 1999 / 2000 / 2005 / 2006 | out / in / in / out |
| 6 | male, year unknown; `M16 m 2010–`, `M21 m`, `M40 m –1986` | M21, M16, M40 (TS today starts with M16) |
| 7 | registered in M40, still eligible; first eligible is M50 | default M40 |

Pricing with competition-group price 1200; result is `compensated / payer`:

| # | Input | Expected |
|---|---|---|
| 8 | group override 900, member override 650 | 650 / G *(existing test)* |
| 9 | group override 250 | 250 / G *(existing test)* |
| 10 | override 250, limit 3, used 3 | 1200 / none *(existing test)* |
| 11 | auto group plus manual group at 250, either order | 250 / manual *(existing test)* |
| 12 | group override 650, member override 900 | 900 / G |
| 13 | override 1500 | 1200 / G |
| 14 | groups A (first in display order) 500, B 0 | 0 / B (today tags A) |
| 15 | member, no overrides anywhere | 1200 / G; default method "other" |
| 16 | limit 1, only use is the event being edited | within limit |
| 17 | limit 0; no limit and 40 uses | out; in |
| 18 | vector 8 with method cash / other | paid 1200, no payer stored / paid 650, payer G |
| 19 | non-member picks a group with override 250 | 250 / picked; emits member-added, then registration-set |
| 20 | `6.5`, `6,50`, `0.07`, empty, `1.005`, `-1` | 650, 650, 7, error, error, error |

Directory for 21–25: `100 Tamm Mari`, `1001 Tamme Maarja`, `1234 Kask Jüri`, `12345 Õunapuu Ülle`, `77 Saar Mari-Liis` (club OK Ilves), `78 Ilves Tõnu`, `900 Rebane Siim` (SI 1234567).

| # | Input | Expected |
|---|---|---|
| 21 | `tamm ma` | Tamm Mari, Tamme Maarja |
| 22 | `1234` | 1234 Kask, 12345 Õunapuu, 900 Rebane |
| 23 | `õun`, `oun`, `ül õ` | Õunapuu Ülle (today `õun` finds nothing) |
| 24 | `liis` | Saar Mari-Liis (today nothing) |
| 25 | `ilves` | Ilves Tõnu, then Saar Mari-Liis |
| 26 | sort | Ader, Égert, Eha, Saar, Šmidt, Zimmer, Žukov, Tamm, Uus, Vaher, Wolf, Õun, Äkke, Öpik, Ülesoo, Xavier, Yates *(prototype output)* |
| 27 | member within limit, not registered | in "All" and the group |
| 28 | member, limit used up; not registered / registered today | in neither / "All" only, no colour |
| 29 | non-member registered today; competed before, auto group exists | "All"; "All" and the auto filter |
| 30 | paid, newest first: 500, 0, 800, 800, 300; a single 700 | 500, 1300, 2100; 700, 700, 700 |
| 31 | preference `lühike`, courses Lühike, Pikk; preference `Keskmine` | Lühike preselected and locked; nothing |
| 32 | selected event exists / deleted / never set | kept / cleared / empty *(3 existing tests)* |
| 33 | upload acks seq 1; a page upserts a competitor and mirrors a registration | pending 0, competitor present, registration in recent, status online *(existing sync test)* |
| 34 | SI card bytes `00 00 30 39`, `00 02 04 D2`, `00 0F 42 40` | 12345, 201234, 1000000 *(tests from commit 8296cba)* |
| 35 | SI CRC of `[]`, `[01]`, `[12 34]`, `[12 34 56]`, `[12 34 56 78]` | 0000, 0100, 1234, BABB, 1E83 |
| 36 | set-master; signal(1); ack | `FF 02 F0 01 4D crc crc 03`; `FF 02 F9 01 01 crc crc 03`; `FF 06` |
| 37 | frame `02 E8 06 00 03 0F 12 34 56 crc crc 03` (station code 3) | card 1193046 (today dropped) |

### 2.6 Needs the owner's yes

E4, P3, P5, S2, S4(b), J4, M2, and T1 (today a payment-only edit moves a registration to the top only if it had already synced).

### 2.7 Two bugs in the current code

- **Names beginning with Õ, Ä, Ö, Ü, Š or Ž cannot be found by typing that letter.** SQLite's `LOWER` and `LIKE` are ASCII-only, while the term is lowercased in Rust. Confirmed: `LOWER('Õunapuu') LIKE 'õun%'` is false in SQLite.
- **The SI parser cuts a frame at the first `03` byte.** A station whose code ends in 3, or a card number containing byte `03`, is ignored. Found by reading, not reproduced on hardware. The new framer uses the length byte and checks the CRC.

## 3. In-memory model and search

```rust
pub struct Competitor {                       // 96 bytes + heap
    pub eol: Box<str>, pub first: Box<str>, pub last: Box<str>,
    pub club: Box<str>, pub si_cards: Box<str>,
    pub gender: Option<Gender>, pub birth: Option<Birth>, pub origin: Origin,
    pub sort_key: Box<[u8]>,                  // collation key of (last, first) + EOL
}
pub struct Directory {
    slots: Vec<Option<Competitor>>,           // CompetitorIdx(u32) = slot, stable for the process
    by_eol: HashMap<Box<str>, CompetitorIdx>,
    arena: Vec<u8>, span: Vec<(u32, u16)>,    // one folded search record per slot
    garbage: usize,                           // compact when over 25 %
}
```

The competitor key is the EOL code (as in 04), so the tablet can create competitors offline.

- **Search record**: the competitor's words as `[field tag + length][folded bytes]`, EOL code first. Words come from splitting every field on non-alphanumerics.
- **Query**: tokenise and fold the same way, scan every record, match when each token is a byte prefix of some word. Keep `(rank, idx)`, select the best 500, sort them. It runs on the UI thread on each keystroke: no debounce, no stale results.
- **Folding (matching only)**: lowercase, then map diacritics to the base letter (õ ö to o, ä to a, ü to u, š to s, ž to z, é to e, ł to l, ß to ss) with a hand-written table for U+00C0–U+017F. Both sides are folded, so `oun` and `õun` both find Õunapuu. Cyrillic is only lowercased.
- **Sorting**: one weight byte per character in the order `a b c d e f g h i j k l m n o p q r s š z ž t u v w õ ä ö ü x y`. Digits sort before letters, other diacritics take their base letter's weight, non-Latin sorts last. Comparison is `memcmp`.
- **Views**: `default_ids` (rule G2, sorted) is rebuilt whenever groups, members or registrations change; about 2 ms for 20,000 people, extrapolated from the prototype. Group lists are built on first use. Clearing the search hands the UI `&default_ids`.
- **Incremental update**: an upsert replaces the slot, appends a new search record and repoints `span[idx]`. There is no global order to repair.

Memory: about 340 bytes per competitor (prototype sizes plus estimated allocator and map overhead), so **about 17 MB at 50k and 68 MB at 200k**.

| Operation (dev machine) | 50k | 200k | Tablet target |
|---|---|---|---|
| Search, any query | 0.6–1.0 ms | 2.1–4.7 ms | under 8 ms at 50k |
| Clear search | 0 | 0 | next frame |
| Apply 2,000 directory changes, including building them | 1.6 ms | 1.7 ms | under 1 ms per 500 |
| Load from SQLite with sort keys and search records | 48 ms | 192 ms | section 9 |

`shortcut:` plain scan, no index. If search p95 exceeds 8 ms on the tablet at real size, add a per-record first-letter bitmask, then narrowing from the previous result.

## 4. SQLite

One file, `{data_local_dir}/or-start-list/tablet.sqlite`. Pragmas: `journal_mode=WAL`, `synchronous=FULL` (a committed registration survives power loss), `foreign_keys=ON`, `temp_store=MEMORY`, `journal_size_limit=16777216`.

```sql
CREATE TABLE config (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT, WITHOUT ROWID;

CREATE TABLE event_log (               -- append-only facts created on this tablet (as in 04)
  seq      INTEGER PRIMARY KEY AUTOINCREMENT,
  id       TEXT NOT NULL UNIQUE,       -- UUIDv7: the portal's idempotency key
  type     TEXT NOT NULL,              -- registration.saved, registration.cancelled, ...
  v        INTEGER NOT NULL,
  at       TEXT NOT NULL,              -- UTC, tablet clock; seq is the ordering truth
  payload  TEXT NOT NULL               -- JSON of LocalEvent
) STRICT;
-- sync_state: one row, as in 04 (stream_id, stream_base, acked_seq, epoch, core_cursor, bulk_cursor)

-- Mirrors: safe to drop and refetch by resetting cursors. Each also has 04's `gen` column.
CREATE TABLE competitor (
  eol TEXT PRIMARY KEY, first_name TEXT NOT NULL, last_name TEXT NOT NULL,
  gender INTEGER, birth_year INTEGER, birth_md INTEGER,
  club TEXT NOT NULL DEFAULT '', si_cards TEXT NOT NULL DEFAULT '',
  origin INTEGER NOT NULL DEFAULT 0    -- 0 register, 1 created at a desk
) STRICT, WITHOUT ROWID;
CREATE TABLE correction (              -- desk overlay: a set field wins over the directory
  eol TEXT PRIMARY KEY, gender INTEGER, birth_year INTEGER, birth_md INTEGER, pending_seq INTEGER
) STRICT, WITHOUT ROWID;
CREATE TABLE payment_group_member (
  group_id TEXT NOT NULL, eol TEXT NOT NULL, override_cents INTEGER, comp_limit INTEGER,
  pending_seq INTEGER, PRIMARY KEY (group_id, eol)
) STRICT, WITHOUT ROWID;
-- Small reference tables, replaced whole when their version changes:
--   event(id, name, date)   course(id, event_id, name, length_m, points, sort)
--   competition_group(id, name, gender, min_year, max_year, price_cents)
--   payment_group(id, name, color, override_cents, sort_order, auto)
--   map_preference(eol, course_name, waterproof)   reserved_code(code, claimed)
--   info_page(id, title, body, sort)

-- Current registration per (event, competitor); written by local events and the mirror feed
CREATE TABLE registration (
  event_id TEXT NOT NULL, eol TEXT NOT NULL,
  course_id TEXT,                      -- NULL = undecided
  competition_group_id TEXT NOT NULL,
  full_cents INTEGER NOT NULL, paid_cents INTEGER NOT NULL,
  method INTEGER NOT NULL, payer_group_id TEXT,
  cancelled INTEGER NOT NULL DEFAULT 0, updated_at TEXT NOT NULL,
  pending_seq INTEGER,                 -- local event that produced the row; NULL if from the portal
  PRIMARY KEY (event_id, eol)
) STRICT, WITHOUT ROWID;
CREATE INDEX registration_payer ON registration (eol, payer_group_id, event_id)
  WHERE payer_group_id IS NOT NULL AND cancelled = 0;
```

- **Corrections** need no resolve step on the tablet. Once the register agrees, the overlay equals the source; the portal then drops it from the feed.
- **Echo guard** (04's rule): a feed row is skipped while the local row has `pending_seq > acked_seq`. The same rule covers desk-added members. Section 10 describes one case it does not cover.
- **Startup queries** (store thread): config, sync state, reference tables, all of `competitor`, `correction`, the selected event's registrations, `(eol, payer_group_id, event_id)` where a payer is set (compensation use), and `DISTINCT eol` (competed before).
- **Runtime queries**: none on the UI thread. The store thread appends and upserts by primary key, and loads one event's registrations when the selected event changes. The sync thread has a read-only connection for unacked `event_log` rows.
- **Migrations**: `PRAGMA user_version` and `const MIGRATIONS: &[&str]`, one transaction per step. Before any step, `VACUUM INTO backup/tablet.v{n}.sqlite`. A file newer than the app is refused untouched. Mirrors migrate by drop, recreate and cursor reset; only `config`, `sync_state` and `event_log` need real migrations.

## 5. Threads and message flow

| Thread | Owns | Waits on |
|---|---|---|
| UI | `Model`, UI state, `Draft` | nothing |
| Store | read-write SQLite connection | its command channel |
| Sync | HTTP agent, read-only connection | network, with timeouts |
| SI | serial port | serial read, 100 ms timeout |

```rust
pub type Waker = Arc<dyn Fn() + Send + Sync>;

pub enum UiMsg {
    Loaded(Box<Model>),                            // startup, built off-thread
    Saved { token: u64, changes: Vec<Change> },    // durable
    SaveFailed { token: u64, error: String },
    Changes(Vec<Change>),                          // from sync, at most 500 per message
    Sync(SyncStatus),
    Si(SiEvent),
}
pub enum StoreCmd {
    Append { token: u64, at_ms: i64, events: Vec<LocalEvent> },
    Acked(u64),                                    // from an upload response
    ApplyPage { lane: Lane, changes: Vec<Change>, next: u64 },
    SetConfig(ConfigKey, String),
    LoadEvent(EventId),
    Shutdown,                                      // drain the queue, then exit
}
```

Channels are `std::sync::mpsc`. The UI drains its inbox at the start of a frame for at most 4 ms and asks for another frame if messages remain.

**Saving a registration**

1. Save tapped: `model.commit(&draft, today)` validates, prices once and returns the events (optionally a correction and a member-added, then registration-set).
2. The UI sends `Append` and shows the dialog as saving. Nothing is applied yet.
3. The store thread, in one transaction: inserts the `event_log` rows (assigning `seq` and `id`), calls `project()`, writes the changes, commits with fsync.
4. It sends `Saved` with those changes, calls the waker and signals the sync thread.
5. The UI calls `model.apply(changes)`, rebuilds views and closes the dialog; list and totals update in that frame.
6. The sync thread reads unacked events and posts them. On success it sends `Acked`. On failure the events simply stay unacked and the status bar shows the pending count.
7. On `SaveFailed` (disk full, for example) the dialog stays open with the error.

**A sync page of 2,000 directory changes**

1. The sync thread fetches the page, parses the JSON and builds `Change::Competitor` values including sort keys. It writes nothing itself.
2. The store thread writes them in transactions of 500 rows; the cursor goes in the last one. Between chunks it serves any waiting `Append`, so a save waits behind at most one chunk.
3. After each commit it forwards that chunk as `Changes`. The UI moves 500 structs into slots and appends their search records, and rebuilds views only if a listed competitor was touched.

**Sync scheduling** is 04 section 8: upload 300 ms after a save, a 30 s tick, backoff 2 s to 60 s, pull when the upload response shows new feed data. The one difference here: 04 lets the sync thread write pages on its own connection, while this design sends them to the store thread, so a save never waits on SQLite's write lock behind a page.

## 6. Core types and signatures

```rust
pub struct Cents(pub i64);
pub struct Eol(pub Box<str>);
pub struct CompetitorIdx(pub u32);
pub enum Gender { Male, Female }
pub struct Birth { pub year: i16, pub month_day: Option<(u8, u8)> }    // desk entry may be year only
pub enum PaymentMethod { Cash, Debt, Transfer, Other, Prepaid, Stebby } // last two: decode only
pub enum CourseChoice { Course(CourseId), Undecided }

pub struct CompetitionGroup { pub id: CompetitionGroupId, pub name: Box<str>, pub gender: Option<Gender>,
                              pub min_year: Option<i16>, pub max_year: Option<i16>, pub price: Cents }
pub struct PaymentGroup { pub id: PaymentGroupId, pub name: Box<str>, pub color: Option<[u8; 3]>,
                          pub price_override: Option<Cents>, pub sort_order: i32, pub auto: bool }
pub struct Member { pub group: PaymentGroupId, pub eol: Eol,
                    pub price_override: Option<Cents>, pub limit: Option<u32> }
pub struct Registration { pub event: EventId, pub eol: Eol, pub course: CourseChoice,
                          pub group: CompetitionGroupId, pub full: Cents, pub paid: Cents,
                          pub method: PaymentMethod, pub payer: Option<PaymentGroupId>,
                          pub changed_ms: i64, pub pending_seq: Option<u64> }

#[derive(Serialize, Deserialize)]   // wire names per 04: registration.saved, registration.cancelled,
pub enum LocalEvent {               // competitor.added, competitor.corrected, group.member_added
    RegistrationSet { event: EventId, eol: Eol, course: CourseChoice, group: CompetitionGroupId,
                      full: Cents, paid: Cents, method: PaymentMethod, payer: Option<PaymentGroupId> },
    RegistrationCleared { event: EventId, eol: Eol },
    CompetitorCreated { eol: Eol, birth_year: Option<i16>, gender: Option<Gender>, reserved: bool },
    // source_seen: the register values the tablet had when the correction was made (04)
    CompetitorCorrected { eol: Eol, gender: Option<Gender>, birth: Option<Birth>, source_seen: SourceSeen },
    PaymentGroupMemberAdded { group: PaymentGroupId, eol: Eol },
}

// eligibility.rs
pub fn eligible_groups<'a>(groups: &'a [CompetitionGroup], gender: Option<Gender>,
                           birth_year: Option<i16>) -> Vec<&'a CompetitionGroup>;        // E2–E4
pub fn default_group(eligible: &[&CompetitionGroup],
                     registered: Option<&CompetitionGroupId>) -> Option<CompetitionGroupId>; // E5

// pricing.rs: the only place a price is computed
pub struct PayerCandidate { pub group: PaymentGroupId, pub price: Option<Cents> }  // display order
pub struct Quote { pub full: Cents, pub compensated: Cents, pub payer: Option<PaymentGroupId> }
pub fn quote(full: Cents, candidates: &[PayerCandidate]) -> Quote;                 // P2–P3
impl Quote { pub fn default_paid(&self, m: PaymentMethod) -> Cents; }              // P6
pub fn within_limit(limit: Option<u32>, used_elsewhere: u32) -> bool;              // P5
pub fn parse_euros(input: &str) -> Result<Cents, MoneyError>;                      // P9

// model.rs
pub enum Filter { All, Group(PaymentGroupId) }
pub struct Hits { pub total: usize, pub ids: Vec<CompetitorIdx> }
impl Model {
    pub fn list(&self, f: &Filter) -> &[CompetitorIdx];                            // precomputed
    pub fn search(&self, text: &str, f: &Filter, limit: usize) -> Hits;            // S1–S5
    pub fn jump_index(&self, ids: &[CompetitorIdx]) -> JumpIndex;                  // J1–J4
    pub fn row(&self, c: CompetitorIdx) -> RowView<'_>;      // names, tint, registered flag
    pub fn quote_for(&self, c: CompetitorIdx, group: &CompetitionGroupId,
                     picked: Option<&PaymentGroupId>) -> Option<Quote>;
    pub fn recent(&self) -> &[Registration];                                       // T1
    pub fn totals(&self) -> [Cents; 3];
    pub fn open_draft(&self, c: CompetitorIdx) -> Draft;
    pub fn new_competitor_draft(&self) -> Draft;
    pub fn commit(&self, d: &Draft, today: Date) -> Result<Vec<LocalEvent>, Vec<Invalid>>;
    pub fn apply(&mut self, changes: Vec<Change>);
}

// project.rs: one projection, two consumers
pub enum Change {
    Competitor(Box<Competitor>), CompetitorGone(Eol),
    Correction { eol: Eol, gender: Option<Gender>, birth: Option<Birth> }, CorrectionGone(Eol),
    Registration(Registration), RegistrationGone { event: EventId, eol: Eol },
    Member(Member), MemberGone { group: PaymentGroupId, eol: Eol },
    Reference(Box<Reference>),      // events, courses, groups, map preferences, codes, info pages
}
pub fn project(ev: &LocalEvent, seq: u64, at_ms: i64) -> Vec<Change>;
// store: fn write_changes(tx: &rusqlite::Transaction, changes: &[Change]) -> rusqlite::Result<()>;
```

## 7. Dependencies

Versions from crates.io on 2026-12-19; local toolchain Rust 1.100.1.

| Need | Crate | Notes |
|---|---|---|
| SQLite | `rusqlite 0.44.0`, feature `bundled` | **C toolchain**: compiles SQLite with `cc`. MSVC on Windows CI is needed by the Rust MSVC target anyway. |
| HTTP, blocking | `ureq 3.6.0`, no default features; `native-tls`, `gzip`, `json` | SChannel on Windows, no C build; Linux dev needs OpenSSL headers. The default `rustls` feature now pulls aws-lc-rs (**C, plus CMake/NASM on Windows**): avoid. |
| JSON | `serde 1.0.230`, `serde_json 1.0.157` | |
| Dates, time zone | `jiff 1.1.1` | Bundles the tz database on Windows by default. `Zoned::now().in_tz("Europe/Tallinn")` gives "today" whatever the tablet's zone. Timestamps are UTC. |
| Ids | `uuid 1.29.3`, feature `v7` | |
| Serial port | `serialport 4.10.1` | No C on Windows. Linux default feature needs libudev headers. |
| Data directory | `dirs 7.0.0` | |
| Logging | `log 0.4.35` and a 40-line file sink | Rotate at startup above 2 MB. `simplelog` has had no release since 2024. |
| Single instance | none | `std::fs::File::try_lock` on `app.lock`; checked locally. |
| Device token | `keyring 4.2.0`, only if 04's Credential Manager choice stands | Not evaluated. A row in `config` needs no crate. |
| Tests | `proptest 1.12.0`, `tempfile 3.27.0` | dev only |

Not needed: tokio, reqwest, diesel, crossbeam, a migration crate, a Unicode normalisation crate.

**SportIdent protocol** (from `siSerial.ts`, with the framing fix):

1. Find the port by USB vendor id `0x10C4` (CP210x) or `0x0525`.
2. Open at 38400 baud, 8N1; set DTR and RTS; clear both buffers.
3. Send set-master `FF 02 F0 01 4D crc_hi crc_lo 03` and wait up to 2 s for a reply.
4. Read loop: skip `FF`; a frame is `02 cmd len data[len] crc_hi crc_lo 03`, CRC-16 (polynomial 0x8005) over `cmd len data`.
5. `data` is a two-byte station code, then four card bytes. `E5` (SI5) and `D3` (autosend) use all four; `E6` and `E8` treat the first as 0. `E7` is card removed.
6. Decode: first byte non-zero gives the 32-bit value. Otherwise the 24-bit value; below 500,000 it is `series * 100000 + low16`, or just `low16` when series < 2.
7. On a card: send signal `F9 01 01` (framed), or `FF 06` if that fails, and emit the number. On a read error: report disconnected and retry discovery every 2 s.

## 8. Testing

- **Unit (core)**: every vector in 2.5 as table tests; the fold and collation tables; the SI codec.
- **Property (proptest)**:
  - search equals a naive char-by-char reference on random directories and queries;
  - the collation key is a total order that follows the alphabet string; `fold(fold(x)) == fold(x)`;
  - quote: `compensated <= full`; no payer implies `compensated == full`; adding a group never raises the price; group order does not matter;
  - **a `Model` after any sequence of `apply` equals a `Model` loaded fresh from the store**;
  - a mirror page applied twice equals once; the echo guard never regresses a row;
  - the SI framer yields the same frames for any chunking and survives garbage.
- **Store**: in-memory SQLite for projection; a temp file for durability (append, drop the connection uncleanly, reopen, event present); a fixture database per past schema version.
- **Sync**: `trait Portal { fn upload(&self, b: &Batch) -> Result<Ack, PortalError>; fn pull(&self, lane: Lane, since: u64) -> Result<Page, PortalError>; }` with a `FakePortal` that dedupes by event id. Cases: 50 saves offline then reconnect (uploaded once, in order); response lost after the server committed; timeout; wrong key; a 2,000-row page with more to come; a local edit racing its own echo.
- **Headless desk run**: store thread, sync thread and fake portal, no window. A script searches, opens a draft, commits, and checks that the model, the SQLite file and the fake portal agree.
- **Performance**: an ignored release test asserts search and load times at 200k; the exe has a `--bench` flag that prints the same numbers on the tablet.
- **Hardware**: `cargo run -p or-si --example si_dump` against a real station.

## 9. Startup and budget

| Step | Thread | Dev machine, 50k / 200k | Tablet budget, 50k |
|---|---|---|---|
| Lock file, log, data dir | UI | under 1 ms | 5 ms |
| Window, first frame ("Laadin…") | UI | depends on toolkit | 300 ms |
| Open DB, check `user_version` | store | under 1 ms | 20 ms |
| Config, reference data, event registrations, compensation and competed-before sets | store | not measured | 80 ms |
| Read all competitors, build sort keys | store | 31 / 124 ms | 250 ms |
| Build search records | store | 17 / 69 ms | 100 ms |
| Build views, send `Loaded` | store, UI | about 2 ms | 20 ms |
| **List usable** | | | **under 1.0 s; 2.5 s at 200k** |
| First sync, SI auto-connect | sync, SI | after the list is usable | never blocks |

The window appears before the data is ready and stays responsive. There is one load path and no partly loaded state: search switches on when `Loaded` arrives.

## 10. Differences from `04-sync-protocol.md` to settle

Agreed already: the EOL code is the competitor key; a registration's key is (event, competitor); the feed mirrors registrations of all events, so compensation use and "competed before" are derived on the tablet; five event types; `synchronous=FULL`.

1. **A stale feed row can briefly undo a local edit.** 04 acknowledges an upload before projecting it, and the projector can be skipped when its lock is busy. If a registration is edited twice in quick succession, the feed row from the first edit can arrive after the second edit is acknowledged; the guard passes and the tablet shows the older state until the next pull. Fix: feed rows of tablet-writable collections carry the `seq` of the last event applied for that key, and the tablet skips a row whose `seq` is below its `pending_seq`.
2. **"Other" without a payer.** Today staff can save method "other" with no group. 04 renames the method to `group` and does not say whether it is valid without a paying group. Rules P7 and P8 here still allow it. Recommend requiring a group; it is a visible change.
3. **Compensation count.** 04 counts every event; rule P5 here excludes the event being edited. Without the exclusion, editing a registration that used the last allowed event loses its payer.
4. **Cancelled registrations** stay as rows with `cancelled = 1` (04); the in-memory model drops them.
5. **Who writes pages**: the store thread here, the sync thread in 04 (see section 5).

## Not checked, and risk

Not checked: anything on the real tablet (the "5 times slower" factor and every tablet budget are assumptions), commit time with `synchronous=FULL` on its storage (the prototype ran on tmpfs), and a Windows build of `ureq` with `native-tls`.

Risk: the rule changes in 2.6 and items 1–3 of section 10 change what staff see or what counts as compensation; they need a decision before coding.
