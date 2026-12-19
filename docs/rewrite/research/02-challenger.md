# 02 — Challenger: is leaving Tauri justified?

## 1. Verdict

**Stay on Tauri v2 / WebView2, re-architected, and make an in-app on-screen keyboard the primary way to type.** Leaving Tauri is not justified by the evidence: the slowness, and probably much of the keyboard failure, come from how the app uses Tauri (multi-second synchronous commands on the window's UI thread, unbounded lists, a clear button that takes focus), plus Windows 11 touch-keyboard flakiness that Flutter, Avalonia, WinUI 3 and winit-based Rust toolkits share or handle worse. Confidence: about 75% that staying is right, about 90% that a framework change alone fixes neither top problem; if the owner still wants out, native Rust with an in-app keyboard is the only alternative worth its cost.

## 2. Keyboard root cause and fixes

Nothing here was reproduced on the tablet. The mechanism is read from current Chromium source, Microsoft and Tauri docs, and the app code.

**How WebView2 (Chromium) decides to show the keyboard**

- It shows on a recognised *tap* in an editable element, with touch or pen as the last pointer type. Press-and-hold on an **empty** field deliberately does not show it ([`DidHandleGestureEvent`](https://chromium.googlesource.com/chromium/src/+/HEAD/third_party/blink/renderer/core/frame/web_frame_widget_impl.cc), [`virtual_keyboard_controller_win.cc`](https://chromium.googlesource.com/chromium/src/+/HEAD/content/browser/renderer_host/virtual_keyboard_controller_win.cc)).
- It then calls `IInputPane2::TryShow` after a 300 ms debounce and ignores the result ([source](https://chromium.googlesource.com/chromium/src/+/HEAD/ui/base/ime/win/on_screen_keyboard_display_manager_input_pane.cc)). Microsoft calls `TryShow` "best effort": shown "only if a hardware keyboard is not available", rejected if the app is not in the foreground ([docs](https://learn.microsoft.com/en-us/uwp/api/windows.ui.viewmanagement.inputpane.tryshow)).
- Chromium sets `virtual_keyboard_shown_ = true` *before* it knows the outcome and skips `TryShow` while that flag is set. One refused request therefore turns every further tap in the same field into a no-op until focus leaves the field. This matches "tap several times".
- Focus moving to any non-editable element hides the keyboard.

**What in the current code can trigger it (ranked hypotheses)**

1. **Synchronous commands on the UI thread.** `desktop_bootstrap`, `desktop_query_competitors` and `desktop_select_event` are plain `pub fn` (`apps/desktop/src-tauri/src/commands.rs` lines 42, 64, 73). Tauri runs non-async commands on the main thread ([docs](https://v2.tauri.app/develop/calling-rust/)). Every search, every clear and the reload after each 60-second sync therefore freeze the window's message pump for as long as the 50,000-row scan takes. WebView2 depends on that pump ([threading model](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/threading-model)), and cross-process child windows share an input queue with their parent ([example](https://bugzilla.mozilla.org/show_bug.cgi?id=818059)). Taps during a freeze are late or lost, and a keyboard request that lands then can be refused, which arms the stale flag above.
2. **The clear button takes focus.** In `SearchBar.tsx` the MUI `IconButton` receives focus on tap, so Chromium hides the keyboard, and nothing refocuses the input. Staff must tap the field again at the app's slowest moment (clearing the search, problem 1.1). The two worst field complaints are probably one problem.
3. **Windows itself.** MSI documents "touch keyboard intermittently fails to appear" on first tap as OS-level Windows 11 behaviour, with "always show" as the workaround ([FAQ](https://www.msi.com/faq/faq-12460), seen only as a search excerpt). Edge has an acknowledged, low-priority "second tap after dismissing shows nothing" bug in its own find box ([WebView2Feedback #3493](https://github.com/MicrosoftEdge/WebView2Feedback/issues/3493)). A USB device that enumerates as a keyboard would also suppress it.
4. **Press-and-hold or slightly dragged taps** on an empty search box: no keyboard by design.

I found no Tauri or wry issue about this. [WebView2Feedback #4746](https://github.com/MicrosoftEdge/WebView2Feedback/issues/4746) is specific to a Unity plugin.

**Best fix per technology**

| Technology | State of the Windows touch keyboard | Best fix |
|---|---|---|
| Tauri / WebView2 | Works in principle; failure modes above | In-app keyboard. For the remaining fields: async commands only, keep focus in the field, a Rust-side `TryShow` on each tap with a check and retry, `navigator.virtualKeyboard` for geometry, and Windows set to "Always" |
| Flutter | "Will not pop up the first time", open since 2022, P2 ([#99050](https://github.com/flutter/flutter/issues/99050)) | In-app keyboard |
| Avalonia | Does not show at all, open since 2023 ([#10136](https://github.com/AvaloniaUI/Avalonia/issues/10136)) | Third-party TabTip.Avalonia, or the paid on-screen keyboard |
| Qt Quick | Mostly works through UI Automation | Qt Virtual Keyboard (GPLv3 or commercial, [docs](https://doc.qt.io/qt-6/qtvirtualkeyboard-index.html)) |
| WinUI 3 | Best integration, but it regressed in App SDK 1.5 ([#9479](https://github.com/microsoft/microsoft-ui-xaml/issues/9479)) and 1.6 ([#10349](https://github.com/microsoft/microsoft-ui-xaml/issues/10349), fixed only in 2.2, December 2026) | Use as is |
| Native Rust on winit | No automatic invocation: winit still uses IMM32, TSF support is an open request ([#4843](https://github.com/rust-windowing/winit/issues/4843)) | In-app keyboard, effectively mandatory |

Every option ends at an in-app keyboard, so the keyboard problem does not separate the frameworks.

**Confidence that a fix exists without changing framework:** about 95% through the in-app keyboard; about 60% for making the Windows keyboard reliable on first tap, because part of the fault is in Windows.

**In-app keyboard in a web UI (question 3).** Straightforward and reliable, and it removes the Windows keyboard from search and numeric entry entirely.

- Use no `<input>` for search. Draw the query in a `div`, so nothing is ever "editable" and Windows is never asked.
- Keys act on `pointerdown`, not `click`: each finger has its own pointer, so overlapping two-thumb taps all register. Add `touch-action: none`, `user-select: none`, and suppress `contextmenu`.
- A `keydown` listener on the window covers hardware keyboards and development on Linux.
- About 40 keys: the Estonian alphabet, digits, space, backspace. The one-time settings fields can keep the Windows keyboard.
- It also solves landscape, because we choose its size and place (for example list left, keyboard right).
- Field evidence: a commenter on [WebView2Feedback #3685](https://github.com/MicrosoftEdge/WebView2Feedback/issues/3685) runs a fully JavaScript keyboard on touch-only WebView2 devices, and it kept working when other input failed.

**Before committing**, ship a one-file test exe to whoever holds the tablet with three variants (plain input, input plus Rust `TryShow`, in-app keyboard) and an on-screen event log.

## 3. Scorecard and the remaining answers

Scale: ++ strong, + good, 0 neutral, − weak, −− disqualifying or very costly.

| Goal | Tauri re-architected | Flutter | Avalonia | Qt Quick | WinUI 3 / WPF / MAUI | Native Rust (generic) |
|---|---|---|---|---|---|---|
| 1. Speed (list, search) | + one frame per update; cold start and RAM remain | ++ | + | ++ | + | ++ |
| 2a. Windows keyboard on first tap | 0 | − | −− | + | + (with regressions) | − |
| 2b. In-app keyboard | ++ | + | 0 (paid or build it) | ++ (licence) | 0 | + |
| 3. Landscape with keyboard | ++ CSS grid, our own keyboard | + | + | + | + | + |
| 4. Visual quality per hour of work | ++ | ++ | + | + | + | 0 |
| 5. Simple unsigned install | + single exe on Windows 11 | 0 folder with DLLs ([docs](https://docs.flutter.dev/platform-integration/windows/building)) | + | 0 exe plus DLLs | 0 | ++ |
| 6. Fit with a Rust core | ++ | + bridge and codegen | − FFI, or rewrite in C# | 0 cxx-qt | − | ++ |
| Develop on Arch, build in Windows CI | + UI runs in Chrome; WebKitGTK differs from WebView2 | + Windows build needs a Windows host | ++ | + | −− cannot run on Linux | ++ |
| New language or toolchain cost | ++ none | −− Dart, Flutter SDK | − .NET, XAML | −− C++, QML, CMake | −− | + new UI model only |
| AI-agent fluency | ++ | + | 0 | 0 | + | − |
| Portal-authored HTML pages | ++ | 0 | − | + HTML subset | 0 | −− |
| Android later | 0 exists, failed once | ++ | + | + | −− | 0 |
| Risk with no tablet access | + most field-tested touch stack on Windows | 0 | − | 0 | −− | − GPU drivers, scroll physics |

**Would re-architected Tauri meet the speed goal (question 2)?** Yes, with margin. I measured vanilla DOM in headless Chrome on the dev machine with CPU throttling, timed to the next frame:

| Rows replaced | 1× | 4× to 12× throttle |
|---|---|---|
| 25 to 50 (limited or virtualised) | 7 to 17 ms | 16 to 34 ms |
| 300, not virtualised | 26 ms | 105 to 195 ms |
| 5,000 (today's broad search) | 0.3 s | 1.4 to 2.3 s |

A Rust in-memory prefix search over 50,000 people returning 50 rows costs a few milliseconds plus a small IPC message. What stays slower than native: cold start (WebView2 process launch), memory (several hundred MB across processes), first render of heavy MUI/Emotion dialogs (use plain CSS on the tablet), and large IPC payloads on Windows (informally 200 ms for 10 MB, [discussion](https://github.com/orgs/tauri-apps/discussions/11915)), which the design avoids.

**Distribution (question 5).**

- Tauri's release exe is already a single file with assets embedded. It needs the WebView2 Runtime, which is part of Windows 11 ([docs](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution)). The current workflow already uploads that bare exe, so no installer is required.
- SmartScreen treats any unsigned exe the same.
- The real differences: the Evergreen runtime updates outside our releases, so fixes and regressions arrive unannounced (pinning costs a 250 MB folder); and a native exe depends only on GPU drivers.

**Leaving the web stack (question 6).**

- Lose: CSS layout and media queries for both orientations; HTML rendering of info pages (native needs a renderer or a new page format); design and components shared with the portal; devtools and hot reload; browser-based development with Playwright, and WebDriver tests against real WebView2 on `windows-latest` ([docs](https://v2.tauri.app/develop/tests/webdriver/)); the highest AI-agent fluency.
- Gain: one process and one language, no IPC, instant start, far less memory, no runtime drift, and no host-thread coupling.

## 4. Strongest argument against this verdict

The owner's year of bad field experience is with exactly this stack, and I cannot prove on the tablet that WebView2's touch path is clean. [WebView2Feedback #3685](https://github.com/MicrosoftEdge/WebView2Feedback/issues/3685) is open and tracked since 2023: touch stops working inside WebView2 on CPU-starved, touch-only devices ("on a potato, it's almost sure … within minutes", September 2026). The reports are from WinUI and MAUI hosts and Microsoft could not reproduce it in other .NET hosts; Tauri uses plain windowed hosting, so it probably does not apply, but that is inference. A single-process native Rust UI removes this whole class (multi-process input routing, runtime drift, thread coupling), and once the keyboard is in-app its weak OS keyboard support stops mattering. If the native-Rust agent shows a toolkit with proven touch scrolling and rendering on Windows tablets, simplicity and the owner's motivation are real reasons to take it.

## 5. What I could not verify

- Anything on the tablet. Its CPU, GPU, attached HID devices and current "Show the touch keyboard" setting are unknown.
- Whether `TryShow` is actually refused while the host thread is blocked, and whether WebView2 shares the host's input queue. Hypothesis 1 rests on both.
- Whether the Windows "Always" setting affects `TryShow` (setting described only by a [third-party tutorial](https://www.elevenforum.com/t/turn-on-or-off-show-touch-keyboard-when-no-keyboard-attached-in-windows-11.3173/)).
- Whether #3685 affects windowed hosting.
- The benchmark is headless Chrome on a Ryzen 5800X with emulated throttling and no React, not WebView2 on the tablet.
- Flutter, Avalonia, Qt and WinUI findings come from issue trackers and docs, not hands-on use. Avalonia cross-publishing from Linux and the WinUI/MAUI "no Linux" rating are from memory.
- Why the Android install failed.
- Tauri v3's bundled-Chromium runtime (alpha, [#14963](https://github.com/tauri-apps/tauri/issues/14963)), which would give one engine on Linux and Windows.

Skipped: a hands-on prototype in any alternative toolkit, and measuring the current app. Main risk: the keyboard diagnosis is source reading, so run the three-variant test exe on the tablet before the design is locked.
