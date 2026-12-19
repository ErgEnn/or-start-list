# OR Start List — rewrite goals and ideas

Part 3 of 3 of the rewrite brief. See also `01-current-features.md` and `02-problems.md`.

This records the owner's intentions and ideas for a from-scratch rewrite, plus open questions for whoever designs it. It is input for a design, not a design.

## 1. Decisions already made

- **Rewrite from scratch**, both the app and the portal.
- **No backwards compatibility.** Current data will be archived. No migration of old data, no support for old devices or old sync formats.
- The feature set in `01-current-features.md` sections 3 and 4 is the baseline. Section 5 (unused parts) is not.

## 2. Goals, in the owner's priority order

1. **Speed in the app.** Above all, going from a search back to the default list must feel instant. Search itself should be fast too.
2. **Reliable text entry on Windows touch tablets.** Tapping a text field must bring up the on-screen keyboard the first time, every time.
3. **Work well in landscape as well as portrait**, including while the on-screen keyboard is open. The list must stay visible while typing.
4. **Better visual design**, without losing ease of use in the field: large touch targets, readable text, adjustable text size, usable by non-technical volunteers.
5. **Simple installation** on the tablets, without needing a paid code-signing certificate or a company registration.
6. **A cleaner architecture**, designed around the requirements now that they are known.

## 3. Ideas from the owner (not decisions)

### 3.1 Event sourcing

- The owner thinks an event-sourced design from the start may be a good fit.
- Reasoning: the app and portal must always sync with each other, and an append-only log of events is a natural way to track what has and has not been synced.
- It would also address several current problems: no registration history, desk corrections that never reach the portal, and whole-table rewrites on every sync.
- The current outbox (per-device sequence numbers, four change types) is already a small step in this direction.

### 3.2 Moving away from Tauri

- The owner suspects Tauri contributes to the performance problems and possibly to the on-screen keyboard problem.
- A native Rust GUI framework was mentioned as something that might fix the keyboard problem. No framework has been chosen.
- Tauri was originally picked for easy cross-platform support including Android. That did not work out in practice.

## 4. Cautions for the designers

These come from reading the current code and from general knowledge of the platforms. Each should be checked before it drives a decision.

1. **Most of the list slowness looks like application design, not Tauri.** See `02-problems.md` section 2. A new framework alone will not fix an unlimited, unindexed search or a full reload every minute. Measure the current app first if practical.
2. **The on-screen keyboard is the riskiest part of a framework change.** Windows decides whether to show the touch keyboard based on whether it recognises the focused element as a text input. GUI toolkits that draw their own widgets do not always get this right. Before committing to any framework, build a one-screen prototype with a text field and test it on the actual tablets, in tablet mode and desktop mode, with and without a hardware keyboard attached.
3. **Also test the fallback.** An in-app keyboard (letters and digits drawn by the app itself) would remove the dependency on Windows entirely and would let the layout be designed around it. Search input here is short: names, EOL numbers, SI numbers. This may be the most robust answer and is worth evaluating on its own merits.
4. **Unsigned Windows installers are a framework-independent problem.** Any unsigned executable triggers the same SmartScreen warnings. The rewrite needs an explicit distribution plan: for example accepting the warning with written instructions, a portable executable with no installer, or some other route. Verify current options and costs rather than assuming.
5. **The platform is Windows 11 on one tablet model.** Android is a nice-to-have with no plan behind it (see section 5). Choose what works best on Windows; treat portability as a tiebreaker.
6. **Event sourcing has costs.** Reference data (50,000 competitors imported from the federation) is not naturally event-shaped. A workable split may be: event log for things people do at the desk and in the portal; versioned snapshots or deltas for the imported directory. The designers should decide where the boundary lies.

## 5. Open questions

Answered by the owner (December 2026):

1. **Platforms.** The only device in use is a rugged Philips tablet running Windows 11. That is the target. Easy cross-platform support is preferred and Android would be nice to have, but there is no plan for Android now. Do not let Android complicate the design.
2. **Tablets per event.** One tablet per event, and one event per day. The owner sees no use case for more and considers multi-tablet support an overcomplication. Do not design for concurrent tablets at one event.
3. **Corrections made at the desk.** They must flow back to the portal.
   - The directory comes from the official register. When it is wrong (for example a wrong gender), staff must be able to correct it on the tablet.
   - The portal needs a view listing every correction made on a tablet that the official register does not yet reflect, so admins can go and fix it at the source.
   - Once the source is fixed, the next import brings the corrected value and the correction is resolved.
   - Until then, the corrected value should be used in place of the source value for that field, at later events too. The owner leaned this way but was not fully certain; confirm before building.
4. **New competitors.** The desk flow stays minimal: EOL code only, plus birth year and gender, which are needed only to pick the competition group. New people arrive in one of two ways:
   - **Paper form.** A form with pre-reserved numbers is filled in by hand. The person gets a reserved number, and someone later enters the form into the official register. This is the case the desk flow serves: staff enter just the code, and the name arrives later through the register.
   - **Self-service.** The person registers a number on the federation website from their phone. It is published to the register at once, the portal's import picks it up within minutes, and it then appears on the tablet. No desk flow is needed.
5. **Live count page.** Still needed, public, no login. Officials at the finish keep it open in a browser to compare the number registered with the number finished, so they know whether everyone is out of the forest.
6. **Rental SI cards.** Not in use. Do not design or implement it now.
7. **Portal hosting.** Stays self-hosted with Docker and PostgreSQL.
8. **Federation register.** Still available in the same XML and CSV forms.

The owner also put the directory at about 50,000 competitors. The original project description said 200,000.

For the designers:

1. How is the default list kept cheap to show (precomputed and held in memory, or an indexed query)?
2. What is the search design for 50,000 people on a low-power tablet (prefix index, full-text index, in-memory index)?
3. How are desk corrections stored so that they override the source per field, survive imports, and resolve themselves once the source agrees?
4. How are money amounts represented? Pick one unit and one type everywhere.
5. How is the paying group recorded on a registration? It should be a reference, not text.
6. Where does pricing logic live so that it exists exactly once?
7. What does the layout do in landscape with a keyboard showing?

## 6. Earlier ideas not yet built

From the original project description (`docs/APP_DESCRIPTION.md`):

- Registering brand-new competitors with full details (name, SI card, date of birth, club, email). No longer wanted: see the owner's answer 4 in section 5.
- Card payments through a POS terminal when there is connectivity.

Tried and removed or abandoned:

- Stebby payment integration (removed).
- Desktop auto-update (added, then reverted).
- Android build (build existed; installation problems).

## 7. Non-negotiable requirements carried over

- **The tablet works completely on its own.** Everything is saved locally first, always. No data is ever lost.
- **A missing or very slow connection never makes the app hang or become unusable.** It keeps working from its local data.
- **Sync happens only while the app is running**, whenever a connection is available. No separate background service. With a steady connection, each registration is uploaded as it is made; otherwise changes wait locally and upload when the connection returns.
- Sync is automatic and safe to repeat.
- The app is in Estonian. All text is translatable.
- Touch-first: large targets, adjustable text size.
- Summing the last few registrations for a family or group must stay quick.

## 8. Added by the owner after the first design round (December 2026)

**Vouchers instead of compensation limits.** Placing competitors in payment groups with a limit, and tracking "times compensated" against "times left", was finicky. Wanted instead:

- An admin gives a competitor single-use vouchers. Each gives the custom price once. A used voucher cannot be used again.
- In the portal the admin says how many vouchers each person gets, and can remove some or add one-off vouchers by hand.

**Stebby.** Planned for later, not to be built now: the system reads Stebby's site for people who registered and paid online, and gives each a voucher so they are in the Stebby group once. When the event date passes, that voucher is used up or removed, so it cannot be used at the next event.

Needed now: Stebby's data is sometimes late or missing (sync trouble, or the person paid after the last sync). Someone then arrives saying they paid through Stebby but has no voucher. Staff must still be able to register them as a Stebby payer on the spot, by checking or by trusting them. So Stebby is offered as a payment method in the registration form, the price to pay is 0 as if already paid elsewhere, and the two sides are reconciled later.
