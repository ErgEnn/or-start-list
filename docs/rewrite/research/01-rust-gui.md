# 01 — Native Rust GUI toolkit for the tablet app

Researched 2026-12-19. "Verified" means read in the source at the stated version, or run on this machine (Arch, Rust 1.100.1). Nothing was run on Windows. Experiment code is in `/tmp/claude-1000/s/610303278926/scratchpad/exp/`.

## 1. Recommendation

**Use egui/eframe 0.38.1 and make an in-app keyboard the primary way to type; Slint 1.19.1 is the runner-up.** egui is the only mature candidate that gives the app every touch point (id, phase, position) in its normal input stream, so two-finger rollover typing works and is testable headless on Linux: my test typed "õšab" correctly on egui and "õšaa" on Slint. Slint looks better out of the box and has a stable 1.x API, a CPU renderer and real Android support, but its `TouchArea` is single-pointer, and the only workaround is an unstable winit hook that its test backend cannot exercise.

One assumption to drop: **no Rust toolkit makes the Windows touch keyboard appear reliably.** All of them take text through IMM32 and none implements TSF. Chromium/WebView2, which the current app uses, is the stack that does the most here (a TSF text store plus an explicit `TryShow`), and it is still flaky on the tablet.

## 2. Comparison

✔ good, ~ partial, ✘ missing, n/c = not checked. Criteria numbers match the brief.

| Toolkit (version, date) | 1 Windows touch keyboard | 2 Raw multi-touch on Windows | 3 Touch scroll | 4 Virtual list | 5 Looks, layout | 6 Rich text | 7 Headless test on Linux | 8 Windows delivery | 9 Android | 10 Maturity, licence |
|---|---|---|---|---|---|---|---|---|---|---|
| **egui / eframe 0.38.1** (2026-12-15) | IMM32 through winit 0.30.13. Exposes a UIA text pattern through AccessKit; auto-show unproven. Manual `TryShow` through `Frame::window_handle()` | ✔ `Event::Touch {id, phase, pos}` per finger. Test passed | ✔ Drag, inertia, rubber band | ✔ `ScrollArea::show_rows` | ~ Plain by default, fully restylable. Layout is code | ~ `LayoutJob` has every attribute needed; write a small block renderer | ✔ `egui_kittest`, official. Needs a Vulkan adapter (GPU or lavapipe) | Single exe, 18–21 MB stripped on Linux. wgpu (DX12, Vulkan, GL). No built-in CPU renderer | ~ Runs; soft keyboard issue #5590 open | MIT/Apache. Five breaking 0.x releases in 2026. 13.6 M recent downloads |
| **Slint 1.19.1** (2026-11-24) | Same IMM32 and AccessKit position. `text-input-focused` plus `Window::window_handle()` for a manual show | ✘ `TouchArea` is single-pointer; a second finger starts a pinch recogniser. Test gave wrong text. Raw touches only through `unstable-winit-030` | ✔ `Flickable` is built for touch | ✔ `ListView` with a lazy `Model` | ✔ Best: declarative, states, animations, live preview | ~ `StyledText`: no headings, no highlight | ✔ Testing backend with CPU renderer, no GPU needed. Crate is "internal", not semver | Single exe, 24 MB stripped on Linux. GL, Skia or CPU renderer | ✔ Official backend | Stable 1.x API since 2023. GPL-3.0, or royalty-free with attribution, or paid |
| iced 0.14.0 (2025-12-07) | IMM32. No accessibility tree (PR #1849 open), so no UIA route | ✔ `touch::Event::FingerPressed {id, position}` | ✘ Drag only, no inertia | ✘ None | ✔ | ~ `markdown`, `rich_text` | ✔ `iced_test` | wgpu plus CPU fallback; size n/c | ✘ (#302 open) | MIT. No release for 12 months; master uses git forks of winit and cosmic-text |
| GPUI 0.3.0 (2026-12-09) + gpui-component 1.0.0 (2026-12-14) | IMM32. `request_virtual_keyboard()` does nothing on Windows | ✘ Windows backend emits no touch events; a finger arrives as a mouse | ✘ A finger drag selects text instead of scrolling | ✔ `uniform_list` | ✔ | n/c | ~ n/c | D3D11; n/c | n/c | Apache-2.0. Moved to its own repo this year; component kit reached 1.0 five days ago |
| Freya 0.5.4 (2026-11-22), 0.6.0-alpha.5 | IMM32 through winit | ✔ Events carry `finger_id` | n/c | ✔ `VirtualScrollView` | ✔ Skia | ~ `freya-markdown` | ✔ `freya-testing` | n/c | ~ | MIT. One main maintainer; 0.6 is an alpha rewrite pinned to a winit beta |
| Xilem / Masonry 0.5.0 (2026-12-03) | IMM32 through winit | ~ n/c | n/c | ✔ `virtual_scroll` | ~ | ~ | ✔ CPU render in `masonry_testing` | n/c | ~ | Apache-2.0. README says "alpha" |
| Dioxus Native 0.8.0-alpha.4, Blitz 0.3.0-beta.8 | IMM32 through winit | n/c | n/c | n/c | ✔ Real CSS | ✔ Renders HTML | n/c | n/c | ~ | MIT/Apache. Alpha and beta; form controls are still a goal |
| Makepad 1.0.0 (crates.io, 2025-05-13); repo is 2.0.0 | IMM32, own backend | ✔ Handles `WM_POINTER` | n/c | ✔ | ✔ | ~ | n/c | n/c | ✔ | MIT/Apache. 2.0 with a new DSL exists only in git; thin docs |

Vizia 0.5.0 and Floem (crates.io release from 2024) offer nothing that beats the top two on criteria 1 and 2.

## 3. The top two in detail

### egui / eframe 0.38.1 (winner)

1. **Windows keyboard.** winit's Windows backend only calls `ImmAssociateContextEx` ([ime.rs](https://github.com/rust-windowing/winit/blob/master/winit-win32/src/ime.rs)); winit's soft-keyboard issue [#1823](https://github.com/rust-windowing/winit/issues/1823) is still open. The one field report, [egui discussion #2212](https://github.com/emilk/egui/discussions/2212) (2022, unanswered), says the keyboard does not open. Since then egui exposes `TextEdit` as a UIA Edit control with Text and Value patterns through [AccessKit](https://github.com/AccessKit/accesskit/blob/main/adapters/windows/src/node.rs), which is what [Microsoft says](https://learn.microsoft.com/en-us/windows/apps/develop/input/respond-to-the-presence-of-the-touch-keyboard) a custom control needs. Nobody has reported whether that is enough. The manual route is what [Chromium does](https://github.com/chromium/chromium/blob/main/ui/base/ime/win/on_screen_keyboard_display_manager_input_pane.cc): `windows::core::factory::<InputPane, IInputPaneInterop>()?.GetForWindow(hwnd)`, then `TryShow()`, `OccludedRect()` and the `Showing`/`Hiding` events. `IInputPaneInterop` is in `windows::Win32::System::WinRT` (windows 0.101.0). The HWND comes from `eframe::Frame::window_handle()`; the trigger is `ctx.text_edit_focused()`. This code compiles for both Windows targets (`exp/win-check/src/main.rs`).
2. **Raw touch.** winit 0.30.13 handles `WM_TOUCH` and `WM_POINTER*` and egui-winit forwards every one as `egui::Event::Touch { device_id, id, phase, pos, force }` ([`on_touch`](https://github.com/emilk/egui/blob/0.38.1/crates/egui-winit/src/lib.rs)); only the first finger is also turned into a mouse pointer. The keyboard widget reads `ui.input(|i| i.events)` and treats each `TouchPhase::Start` inside a key rectangle as a key press. Verified: `exp/egui-proto/tests/proto.rs` sends A↓ B↓ A↑ B↑ and A↓ B↓ B↑ A↑ and gets "õšab". Either append to the search `String` directly, or push `Event::Text` in `App::raw_input_hook` and set `input_options.surrender_focus_on = SurrenderFocusOn::Never` so a `TextEdit` keeps focus.
3. **Scrolling.** `ScrollArea` drags its content, applies the release velocity and rubber-bands ([scroll_area.rs](https://github.com/emilk/egui/blob/0.38.1/crates/egui/src/containers/scroll_area.rs), "Drag contents to scroll (for touch screens mostly)"). By design, rows that sense only clicks still let a drag scroll; I did not test that.
4. **Virtual list.** `ScrollArea::vertical().show_rows(ui, row_height, total, |ui, range| …)`. Verified with 50,000 rows.
5. **Looks.** Custom fonts through `FontDefinitions` (the bundled font already renders õäöüšž, see `exp/egui_proto.png`), rounded shapes and colour chips through `Painter`, simple motion through `ctx.animate_bool_with_time`. The text-size slider is one call: `ctx.set_zoom_factor(1.0..=2.5)`. Portrait versus landscape is an `if` on `ui.available_size()`. The default theme looks like a debug tool, so the theme must be designed on day one.
6. **Rich text.** `LayoutJob` with `TextFormat { font_id, color, background, italics, underline, .. }` and `halign` covers every item in the brief including highlight. Lists and headings are a per-block loop.
7. **Tests.** `Harness::builder().with_size(..).wgpu().build_ui_state(..)`, `harness.event(Event::Touch{..})`, `harness.get_by_label(..).click()`, `harness.render()` or `harness.snapshot(..)`. Ran with `WAYLAND_DISPLAY` and `DISPLAY` unset; the test takes 0.4 s and a clean build 28 s. It needs a Vulkan adapter: this machine's GPU worked, a GitHub Linux runner needs lavapipe. `egui_mcp` (0.35+) lets an agent drive a running app.
8. **Windows.** `cargo check --target x86_64-pc-windows-gnu` and `-msvc` both pass in a `rust:1-slim` podman container (`exp/podman-check.log`), which is the way round having no rustup. A CPU fallback exists only through wgpu (WARP) or the third-party `egui_software_backend` ([#1129](https://github.com/emilk/egui/issues/1129)).
9. **Android.** Possible; the soft keyboard is broken ([#5590](https://github.com/emilk/egui/issues/5590)), which the in-app keyboard sidesteps.
10. **Maturity.** Releases 0.34 to 0.38 in 2026, each breaking: 0.34 replaced `App::update` with `App::ui` and `SidePanel`/`TopBottomPanel` with `Panel`; 0.37 stopped bundling fonts by default in the `egui` crate. An agent's first draft will use old names. Pin the version; the compile-fix loop is seconds.

### Slint 1.19.1 (runner-up)

1. **Windows keyboard.** Same winit and AccessKit position as egui. `TextInputInterface.text-input-focused` says when to show a keyboard and `Window::window_handle()` gives the HWND. Slint ships a [virtual keyboard example](https://github.com/slint-ui/slint/tree/v1.19.1/examples/virtual_keyboard).
2. **Raw touch: fails.** [`TouchState`](https://github.com/slint-ui/slint/blob/v1.19.1/internal/core/input.rs) forwards one finger as a mouse; a second finger down releases the first and arms a pinch recogniser. Verified in `exp/slint-proto/tests/proto.rs`: A↓ B↓ B↑ A↑ typed "aa". The maintainer confirmed single-touch in [discussion #2504](https://github.com/slint-ui/slint/discussions/2504). The workaround is `slint::winit_030::WinitWindowAccessor::on_winit_window_event` (feature `unstable-winit-030`), hit-testing keys in Rust and returning `EventResult::PreventDefault`. That path is not reachable from the testing backend, and master has already renamed it to `unstable-winit-031` (winit 0.31, different touch event types), so that code must be ported at the next Slint upgrade.
3. **Scrolling.** `Flickable` has a velocity tracker and a 100 ms press-forward delay to separate tap from drag.
4. **Virtual list.** `ListView` over `impl slint::Model`. Verified: 16 of 50,000 rows were fetched.
5. **Looks.** The strongest candidate: states, transitions, `FlexboxLayout`, live preview, an agent skill shipped in the crate.
6. **Rich text.** `StyledText` parses Markdown at runtime: bold, italic, underline, strikethrough, colour, links, lists. Headings are rejected (use one element per block). There is no highlight.
7. **Tests.** `TestingBackend` with `renderer_name: Some("software")`, `ElementHandle::find_by_accessible_label`, `window.take_snapshot()`. Works with no GPU. The crate's [README](https://github.com/slint-ui/slint/blob/v1.19.1/internal/backends/testing/README.md) calls it preliminary and not semver; it needs `SLINT_EMIT_DEBUG_INFO=1`.
8. **Windows.** Cross-check passes. The CPU renderer is first-class.
9. **Android.** Official.
10. **Licence.** GPL-3.0-only, or [Royalty-free 2.0](https://github.com/slint-ui/slint/blob/v1.19.1/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md), or commercial. Royalty-free covers desktop, mobile and web apps, excludes embedded systems, and requires either the `AboutSlint` widget on an About screen or the Slint badge on a public web page. A general-purpose Windows tablet qualifies.

### Why the others drop out

- **GPUI**: on Windows a finger is a mouse ([gpui#45](https://github.com/zed-industries/gpui/issues/45), comment of 2026-12-11; the fix, [zed#64205](https://github.com/zed-industries/zed/pull/64205), is unmerged since September).
- **iced**: touch scrolling has no inertia and there is no virtual list ([scrollable.rs](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/scrollable.rs)); no release in a year.
- **Freya, Xilem, Dioxus Native, Makepad**: alpha, beta or git-only APIs, which is the wrong base for agent-written code.

## 4. Risks only the real tablet can settle

Have CI build one `probe.exe` (eframe, four pages, writes `probe.log`). The owner runs it once.

| Risk | Cheapest experiment |
|---|---|
| The current keyboard failures may be a Windows setting, or a device that Windows counts as a hardware keyboard | No code: check the touch keyboard setting under Settings, Typing, and look for HID keyboard devices in Device Manager |
| Does the Windows keyboard open by itself for an egui `TextEdit`? | Probe page 1: tap a plain field 30 times, count |
| Does `InputPane::TryShow` work from a winit window, first time every time? | Probe page 2: field that calls `TryShow` on focus, logs the result and `OccludedRect` |
| Do all fingers arrive, with distinct ids and no delay? Do press-and-hold rings or edge swipes interfere? | Probe page 3: in-app keyboard, type 200 keys with two fingers, log misses and timestamps |
| Scroll feel and tap versus drag on this digitiser | Probe page 4: 50,000-row list, fling and tap |
| GPU driver, start-up time, frame time at the tablet's scaling, rotation | Probe logs the wgpu adapter and frame times; rotate the tablet while it runs |

## 5. Not verified

- Anything on Windows. All Windows claims come from source and a cross `cargo check`.
- Whether AccessKit's UIA text pattern triggers the Windows 11 touch keyboard.
- The exact name and place of the Windows 11 touch keyboard setting (from memory).
- Windows exe size, start-up time, and the tablet's GPU.
- Slint's winit-hook keyboard: reasoned from the API, not built.
- Scroll quality: judged from the physics code, not on glass.
- Inline links inside wrapped rich text in egui: not prototyped.
- Android: nothing built.
- Table cells marked n/c.

Skipped: a visual-design spike in either toolkit, and any measurement of the current Tauri app. Main risk: every Windows claim here is unproven until `probe.exe` runs on the tablet.
