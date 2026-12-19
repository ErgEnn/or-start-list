# OR Start List — problems with the current system

Part 2 of 3 of the rewrite brief. See also `01-current-features.md` and `03-rewrite-goals-and-ideas.md`.

Two kinds of entries, kept apart on purpose:

- **Reported**: what the owner and field staff experienced.
- **Found in code**: what reading the code shows. Nothing here was profiled or reproduced on a tablet. Treat the causes as hypotheses to confirm, not as measurements.

## 1. Reported from the field

### 1.1 Returning from search to the default list is very slow (worst issue)

- Searching takes a couple of seconds and is tolerable.
- Clearing the search to get back to the default list (a few hundred rows) takes so long that it throws people off.
- Everyone who used the app noticed.

### 1.2 On-screen keyboard often does not open

- On the Windows tablets, focusing a text field often does not bring up the on-screen keyboard. Staff have to tap the field several times.
- Seen repeatedly over the past year. It may have improved with Windows updates; this is not confirmed.
- This is a serious problem for a registration desk: staff must be able to tap and type immediately.
- Whether Windows, WebView2 or Tauri is at fault is unknown.

### 1.3 Landscape use was not designed for

- The app was built for portrait. Many people used the tablet in landscape.
- In landscape the on-screen keyboard covers most of the screen, so very little of the list is visible while typing.

### 1.4 The app looks poor

- It was optimised for ease of use in the field, not for looks. Better visuals are wanted.

### 1.5 Installation and distribution

- Android: installing the app on Android tablets ran into problems and was dropped. Cross-platform (Android included) was the original reason for choosing Tauri.
- Windows: the installer is unsigned, which causes install trouble. The owner's understanding is that a code-signing certificate needs a registered company and a lot of bureaucracy, which is not worth it.

### 1.6 General

- Numerous performance issues overall.
- Requirements were unknown at the start and changed often, so the architecture grew without a plan.
- The owner suspects Tauri itself is part of the performance problem.

## 2. Found in code: likely causes of the slow list

These are in the application code, not in Tauri as such. A rewrite in another framework would reproduce them unless they are designed out.

1. **The list is not virtualised.** Every row in the result is a real DOM node. A broad search renders thousands of rows.
2. **Search has no result limit.** A one- or two-letter search returns every match from 50,000 people.
3. **Search cannot use an index.** The query lower-cases five columns and ORs prefix matches across them, with a leading wildcard for SI cards. Each search word forces a full scan of the directory.
4. **Each result row is heavy.** For every row the backend computes eligible competition groups and the effective price, then attaches the full list of eligible groups to the row. All of it is serialised to JSON, sent to the UI, validated with Zod, then rendered.
5. **Clearing the search pays twice.** The UI must tear down the large search result and then build the default list. The default-list query also scans the whole directory, checking each of 50,000 people for group membership or a registration.
6. **Price lookup is a nested linear search.** For each row, each payment group's member list is searched linearly. The "auto" group contains everyone who has ever competed, so this grows every week.
7. **Reference data is reloaded on every query.** Each search reloads all payment groups with members, all competition groups, all group selections and all registrations for the event.
8. **A new SQLite connection is opened for every command**, with pragmas set each time.
9. **The whole UI state reloads after every successful sync**, which is every 60 seconds: full bootstrap, then the list query again.
10. **Sync rewrites whole tables.** Each cycle deletes and reinserts all events, payment groups and members, map preferences, competition groups, reserved codes and info pages, even when nothing changed. The server recomputes that whole payload for every device every minute.

A fair summary for the designers: the default list should be a cheap, precomputed, indexed read of a few hundred rows; search should be an indexed, limited query; and the UI should only draw the rows on screen.

## 3. Found in code: layout

- The screen is one fixed vertical stack: title bar, toolbar with search, filter bar, list, recent-registrations panel, status bar. In landscape with the keyboard up, the list gets what is left, which is close to nothing.
- The quick-jump letter bar needs full height to be usable.
- Competitor, new-competitor and settings forms are centred pop-up dialogs. The keyboard covers their lower half.
- Nothing reacts to orientation or to the keyboard appearing.

## 4. Found in code: data model and correctness

1. **Money units are inconsistent.** Fields named "cents" hold euros in places (`priceOverrideCents`, the portal's `price_cents` columns). There is at least one past rounding bug fix ("0.01 EUR bug").
2. **The paying group is stored inside the payment method text**, as `other(Group Name)`. Compensation use is counted by matching that text. Renaming a payment group silently breaks the count.
3. **Pricing logic exists twice**, once in Rust and once in TypeScript, kept in step by hand.
4. **Registrations have no history.** A change deletes the old row and creates a new one, and nothing records what happened.
5. **Gender and birth date entered at the desk stay on that tablet.** They are not uploaded, and a directory refresh can overwrite them. The owner wants these corrections sent to the portal and listed there (see `03-rewrite-goals-and-ideas.md` section 5).
6. **New competitors are created without names.** This is intended: the name arrives later through the official register.
7. **Compensation counts are only as fresh as the last sync.** With one tablet per event this matters little.
8. **Schema is defined twice in the portal** (Drizzle definitions and hand-written `CREATE TABLE IF NOT EXISTS` run at start-up). There is no real migration history.
9. **Much of the schema and sync payload is dead weight** (see section 5 of `01-current-features.md`).

## 5. Found in code: security and robustness

- Device API keys are capped at 8 characters and are the only device credential.
- All API routes send `Access-Control-Allow-Origin: *`.
- The app has its content security policy disabled and renders portal-authored HTML directly.
- The competitor search builds SQL by string concatenation with manual escaping.
- The `/live` page is public by design, and the owner confirmed it should stay that way.

## 6. Found in code: maintainability

- App text is partly in a translation table and partly hard-coded in components.
- Several unused dependencies remain (i18next, React Query, tRPC, Fuse.js).
- Two near-empty state stores sit beside one 500-line hook that holds almost all app state.
- Few tests: some Rust unit tests for pricing and sync apply; none for the UI or the portal.
