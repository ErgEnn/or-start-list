# OR Start List — current features (as built, December 2026)

Part 1 of 3 of the rewrite brief. See also `02-problems.md` and `03-rewrite-goals-and-ideas.md`.

This describes what the system does today, taken from the code. It is a feature inventory, not a design to copy: the rewrite starts from scratch, with no backwards compatibility and no data migration (existing data will be archived).

## 1. What the product is

Orienteering clubs in Estonia run weekly public events. Anyone can turn up, register at a desk, pay, and receive a map. This used to be a printed start list. The system replaces the paper:

- **Registration app ("the app")**: runs on a touchscreen Windows tablet at the event. Staff find a competitor, pick a course, take payment. It must work with no internet.
- **Portal**: a web app where the event manager prepares data (events, courses, prices, groups) and sees the registrations that the tablets upload.

Scale and conditions:

| Item | Value |
|---|---|
| Competitor directory (national EOL register) | about 50,000 people |
| Default list at an event (regulars) | a few hundred rows |
| Device | one rugged Philips tablet, Windows 11, touch, on-screen keyboard |
| Tablets per event | one; one event per day |
| Connectivity at events | unreliable or absent |
| Users | volunteers, not technical, some with poor eyesight |
| Language | Estonian in the app; Estonian and English in the portal |

## 2. Domain terms

- **EOL number / EOL code**: a competitor's unique ID in the Estonian Orienteering Federation register.
- **SI card**: SportIdent timing chip. A competitor can have several card numbers.
- **Event**: one competition day. Has a name and a date.
- **Course**: a route at an event (name, optional length in km, optional points). A registration picks one course. "?" means undecided.
- **Competition group**: an age and gender category (for example M21). Defined by optional gender and optional min/max birth year. It carries the **price**. Global, not per event.
- **Payment group**: a named, coloured group of competitors, usually people someone else pays for (a school, an employer). It can lower the price and it doubles as a quick filter in the app.
- **Compensation limit**: a per-member cap on how many events the payment group pays for.
- **Map preference**: a pre-assigned course for a competitor, plus a "waterproof map" flag.
- **Reserved code**: an EOL code set aside in advance to hand to a brand-new competitor at the desk.
- **Registration**: one competitor on one course at one event, with price, amount paid and payment method. There is at most one per competitor per event.

## 3. Registration app features

### 3.1 First-time setup and settings

- Settings dialog holds the portal URL and the device API key. Both lock after the first save.
- Text size slider (1.0x to 2.5x, default 1.5x) with live preview. It scales list rows and the competitor dialog.
- "Connect SI reader" button.
- "Sync now" button.
- "Refresh competitors" button: discards the local competitor version and downloads the whole directory again.
- Build number.

### 3.2 Event selection

- On start, a dialog lists all events. Today's event is tagged "TODAY" and bold; past events are greyed.
- The title bar shows the selected event and date. Tapping it reopens the dialog.
- If the selected event is not today, the title bar flashes red, and saving a registration asks for confirmation ("Wrong date").

### 3.3 Main list

- Columns: EOL code, first name, last name. Date of birth is added while a search is active.
- With no search, the "All" view shows the regulars: every member of any payment group (who still has compensation left) plus anyone already registered for this event. Sorted by last name, first name, EOL number.
- Rows are tinted with the payment group's colour. Already-registered rows are shown differently (dimmed or a stronger tint).
- A footer shows the number of rows.

### 3.4 Search

- One search box, debounced 250 ms, with a clear button.
- Searches the whole 50,000-person directory, not just the regulars.
- The text is split into words. Every word must be a prefix of one of: EOL number, first name, last name, club, or any of the competitor's SI card numbers.
- Results where the EOL number matches come first, shortest EOL number first.

### 3.5 Quick filters

- A horizontally scrolling bar: "All" plus one button per payment group, in the group's colour, in the portal's sort order.
- Selecting a group shows only its members (who still have compensation left).

### 3.6 Quick jump by letter

- A vertical bar of letters (Estonian alphabet, including Š Ž Õ Ä Ö Ü). Only letters that occur in the current list are shown.
- Tapping a letter scrolls to the first matching last name and highlights the prefix.
- The bar then switches to two-letter prefixes under that letter (Aa, Ab, ...) with a close button to go back.

### 3.7 Competitor dialog (registering someone)

Tapping a row opens a dialog with:

- Read-only data: names, gender, date of birth, EOL code, SI card, club, waterproof-map flag.
- If gender or date of birth is missing, it can be filled in here.
- **Competition group**: a dropdown of groups the person is eligible for by gender and birth year. The first eligible group is preselected. It locks once a course is chosen.
- **Course**: one large button per course, plus "?". If the person has a map preference matching a course at this event, that course is preselected and locked.
- **Full price**: the competition group's price.
- **Payment method**: cash, debt, transfer, other. ("Prepaid" and "Stebby" exist in the data model but are not offered; the Stebby integration was removed.)
- **Payment group**: shown when the method is "other". If the person is not in a group, staff can pick one, which also adds the person to that group.
- **Paid on site**: the default amount, or a custom amount typed in.
- Buttons: Save, Cancel, Remove registration.

### 3.8 Pricing rules

- Base price = price of the selected competition group.
- A payment group can override it: a per-member override wins over the group's global override.
- If the person is in several groups, the lowest override applies.
- A group is ignored once the member's compensation limit is used up. The person then also drops out of that group's filter, colour and default list.
- The discounted price applies only when the payment method is "other"; with any other method the person pays full price.
- The registration records which group paid.
- "Used" compensation is counted on the portal as the number of distinct events where that group paid for that person.
- One special group type, "auto from registrations", automatically contains everyone who has ever been registered at any event. It has no price effect; it exists so that returning competitors appear in the default list.

### 3.9 Adding a new competitor

- A dialog takes an EOL code (a reserved code or one typed manually), birth year, gender, competition group and course.
- It creates the competitor locally and registers them in one step.
- Names are not captured, on purpose. The flow serves people who filled in a paper form with a pre-reserved number; the name reaches the tablet later through the official register. Birth year and gender are asked only to pick the competition group.

### 3.10 Recent registrations and totals

- A collapsible panel at the bottom lists registrations for the event, newest first: time, name, course, amount paid.
- Running totals show the sum of the last 2, 3 and 4 registrations, so staff can charge a family in one go.
- Tapping an entry scrolls to that competitor and opens their dialog.
- "See all" opens a full-screen table of every registration for the event (number, time, EOL, names, course, paid). Tapping a row opens the competitor.

### 3.11 SI card reader

- Connects to a SportIdent USB station over serial (38400 baud).
- When a card is inserted, the "SI" button lights up. Tapping it puts the card number into the search box.

### 3.12 Info pages

- Rich-text pages written in the portal (opening instructions, price lists and so on), shown full screen with one tab per page.
- Links open in the system browser.

### 3.13 Status bar

- Last successful sync time, connection state (idle, syncing, online, offline), and the count of changes waiting to upload.
- Errors show inline. Tapping one opens the details, including the request and response.

### 3.14 Offline behaviour and sync

- Everything is stored in local SQLite. All registration work is possible offline.
- Local changes go into an outbox with a per-device sequence number. Change types: registration created, registration cleared, new competitor claimed, payment group member added.
- A background loop syncs at start-up, every 60 seconds, and 5 seconds after a local change. Failures back off up to 5 minutes.
- One request does both directions: it uploads the outbox and downloads events, courses, payment groups, competition groups, map preferences, reserved codes, info pages, registrations from other devices, and the changed part of the competitor directory.
- After each cycle the device reports a heartbeat (online or degraded, app version, platform, last error).
- Changing a registration replaces the old one.

## 4. Portal features

### 4.1 Access

- Username and password login for admins. A default admin is created from environment variables.
- Language switch: English and Estonian.

### 4.2 Competitors (the directory)

- A table of the full directory with fuzzy search that runs in the browser (data cached in IndexedDB).
- Import from the federation's register:
  - XML download, daily at 16:00 Tallinn time, caught up at start-up if missed, and on demand from a button.
  - CSV download every 5 minutes, but only while a device has been seen in the last 10 minutes.
- Shows the time of the last import.
- Each competitor row is versioned, so devices download only what changed.

### 4.3 Events

- List by year with registration counts. Create (name and date), edit, delete (removes all its data).
- **Courses tab**: add, edit, remove courses (name, length, points).
- **Competitors tab**: the registrations uploaded by devices, with EOL number, names, course, price, amount paid, payment method, device and time. Shows totals. Exports to Excel with one extra sheet per payment group.

### 4.4 Payment groups

- Create, edit, delete. Fields: name, colour, global price override, sort order, "auto-include everyone from previous events".
- Members: add by search, remove, per-member price override, compensation limit (with a "+1" button), and a "compensated used" count with a list of the events it was used at.
- Import members from CSV by EOL number (unknown numbers are reported). Export to Excel.

### 4.5 Competition groups

- Create, edit, delete. Fields: name, gender (optional), min and max birth year (optional), price.

### 4.6 Map preferences

- Per competitor: course name and waterproof-map flag.
- Add by search, remove, import from CSV, export to Excel.

### 4.7 Reserved codes

- Add codes one at a time or import from CSV. Shows whether each is still reserved and, once claimed, the details that came back.

### 4.8 Info pages

- Create, edit, delete pages with a rich-text editor (headings, lists, links, colours, highlights, alignment).

### 4.9 Devices

- Register a device, which generates a short API key (8 characters, so it can be typed on a tablet). Show and copy the key.
- Table of devices with status, health from the last heartbeat, and last-seen time.

### 4.10 Live count page

- A public page (`/live`, no login) showing the number of registrations for today's event. It refreshes itself. Officials at the finish keep it open to compare the number registered with the number finished, so they know whether everyone is out of the forest.

### 4.11 Other

- An API to import an event from an EOL XML file exists (`packages/eol-import`).
- An audit log table exists; it is used mainly to record directory imports.

## 5. Built but unused (do not carry over without a reason)

- Per-event classes, quick filters, pricing rules and a per-event competitor table: all synced, none used by the app. Prices come from competition groups; filters come from payment groups.
- Course price: stored, not used.
- Rental SI cards: a portal page and table exist, but the page is not in the menu and the app does not use the data.
- A second "publish registrations" upload endpoint and table.
- Separate push, pull, competitors, events, payment-groups and map-preferences sync endpoints: superseded by the single device-cycle request.
- Android build and desktop auto-update: both attempted, both abandoned.

## 6. Current technology (for reference)

- **App**: Tauri v2. UI in React, MUI, Emotion. Backend in Rust with Diesel on SQLite. Window is 1080x1920 portrait.
- **Portal**: Next.js 15, Ant Design, PostgreSQL 16 through Drizzle, NextAuth credentials login. Deployed as a Docker image.
- **Shared**: Zod schemas for domain types and sync messages (`packages/shared`).
- **Builds**: GitHub Actions produce a Windows installer (unsigned) and the portal image.
