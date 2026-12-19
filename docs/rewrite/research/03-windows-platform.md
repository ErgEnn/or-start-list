# 03 — Windows 11 platform: touch keyboard, unsigned distribution

Researched 2026-12-19. "Verified in source" means I read the named file or crate today. "Unverified" means I found no proof; test it on the tablet.

## Part A — Touch keyboard

### Recommendation

1. **Default to an in-app keyboard** drawn by the app (letters incl. õ ä ö ü š ž, digits, backspace, space). It is the only option that does not depend on Windows heuristics, and its size and position are known to the layout.
2. **Offer the Windows keyboard as a setting.** In that mode, call `InputPane::TryShow()` explicitly on every touch tap on a text field, including a tap on an already-focused field. Read the covered area from the `Showing`/`Hiding` events and `OccludedRect`.
3. **Never rely on auto-invocation.** A winit app does not meet the conditions Windows looks for (A1).
4. **Set the tablet to match the mode**, in Settings > Time & language > Typing > Touch keyboard > "Show the touch keyboard": `Never` with the in-app keyboard (so the two never stack), `Always` with the Windows keyboard.
5. Do not use `ITipInvocation`, `TabTip.exe` or `osk.exe`.

### A1. How Windows decides to auto-show

No current Microsoft document describes the Win32 rules. The evidence found:

- **UI Automation.** The focused element must expose TextPattern (or TextChildPattern) and be editable, and the last touch must fall inside its bounding rectangle. Programmatic focus never shows the keyboard. Source: [Microsoft, "The touch keyboard" (Windows 8 era)](https://learn.microsoft.com/en-us/previous-versions/windows/apps/hh465404(v=win.10)). The [current guidance](https://learn.microsoft.com/en-us/windows/apps/develop/input/respond-to-the-presence-of-the-touch-keyboard) (updated 2026-09) still says custom controls must implement the right UIA patterns.
- **WM_POINTER tracking.** WPF's `TipTsfHelper` comment: invocation "was changed to use WM_POINTER message tracking"; WPF calls `TryShow` itself when its legacy touch stack hides those messages ([source](https://source.dot.net/PresentationCore/MS/Internal/Interop/TipTsfHelper.cs.html)).
- **TSF.** A TSF text store gets automatic display unless it sets `TS_SD_INPUTPANEMANUALDISPLAYENABLE`. Chromium sets that flag (verified in `ui/base/ime/win/tsf_text_store.cc`).
- **System caret.** Qt creates an invisible 2x2 caret and comments that it "is important for triggering the on-screen keyboard in touch-screen devices" (verified in current `qwindowsinputcontext.cpp`). Flutter also creates a caret while a text input is active (`text_input_manager.cc`).
- **Settings.** Windows 10: tablet mode, or the `EnableDesktopModeAutoInvoke` value under `HKCU\Software\Microsoft\TabletTip\1.7`. Windows 11 has no tablet mode and a three-way setting: Never / When no keyboard attached / Always ([Insider build 25188 notes](https://blogs.windows.com/windows-insider/2022/08/24/announcing-windows-11-insider-preview-build-25188/)). Registry value `TouchKeyboardTapInvoke` = 0/1/2 is community-sourced only. Firefox ignores tablet mode on Windows 11 (verified in `WinIMEHandler.cpp`).

**What a winit app has** (verified in winit 0.30.13 and winit-win32 0.31.0-beta.5): IMM32 only. No caret, no TSF store, no InputPane call. A grep of egui-winit 0.38.1 and i-slint-backend-winit 1.19.1 finds no touch-keyboard code.

**Does AccessKit suffice?** Unverified. `accesskit_windows` 0.35.3 implements `ITextProvider`, and the touch keyboard service does query UIA providers on touch PCs ([AccessKit #37](https://github.com/AccessKit/accesskit/issues/37)), so it may qualify. I found no report that it works, and a Rust toolkit issue from this month could not confirm it either ([rune #6225](https://github.com/anomalyco/rune/issues/6225)).

### A2. Programmatic methods

| Method | IDs | windows-rs 0.101 | Reliability on Windows 11 |
|---|---|---|---|
| `InputPane::TryShow` / `TryHide`, obtained with `IInputPaneInterop::GetForWindow(hwnd)` | `IInputPaneInterop` 75CF2C57-9195-4931-8332-F0B409E916AF; `IInputPane2` 8A6B3F26-7090-4793-944C-C3F2CDE26276 | Yes. Features `UI_ViewManagement`, `Foundation`, `Win32_System_WinRT`, `Win32_Foundation` | Documented, Windows 10 1607+. Used by Chromium, Firefox, WPF and (2026) React Native Windows. "Best effort": returns false when not foreground, and the docs say the keyboard shows "only if a hardware keyboard is not available" ([docs](https://learn.microsoft.com/en-us/uwp/api/windows.ui.viewmanagement.inputpane.tryshow)). Chromium debounces 300 ms and tracks a shown flag because repeated calls flicker. |
| `IFrameworkInputPane` (`AdviseWithHWND`, `Location`) | CLSID D5120AA3-46BA-44C5-822D-CA8092C1FC72; IID 5752238B-24F0-495A-82F1-2FD593056796; handler 226C537B-1E76-4D9E-A760-33DB29922F18 | Yes. `Win32_UI_Shell` | Notifications and screen rectangle only; cannot show. Avalonia uses it. |
| `ITipInvocation::Toggle` | CLSID `UIHostNoLaunch` 4CE576FA-83DC-4F88-951C-9D0782B4E376; IID 37C994E7-432B-4834-A2F7-DCE1F13B834B (community sources) | No (grep of the crate); declare by hand | Undocumented. Toggle only, so it needs visibility detection first. Needs TabTip.exe running. **Qt does not use it**: current Qt only creates the caret. Windows 11 status unverified. |
| Launch `TabTip.exe` | Path from `HKLM\Software\Classes\CLSID\{054AAE20-4BEA-4347-8A35-64A533254A9D}\LocalServer32` | n/a | Chromium and Firefox keep this only for pre-1607 Windows. |
| `osk.exe` | n/a | n/a | The accessibility keyboard: a separate floating window with no occlusion events. |

**Visibility and rectangle.** Use `InputPane.Showing`/`Hiding` and `OccludedRect`, or `IFrameworkInputPane::Location`. Both are accurate for the docked keyboard only; a floating keyboard reports an empty rectangle ([InputPane docs](https://learn.microsoft.com/en-us/uwp/api/Windows.UI.ViewManagement.InputPane)). Chromium uses only the height, as a bottom inset. `FindWindow("IPTip_Main_Window")` is the legacy path; avoid it.

Sketch (not compiled):

```rust
use windows::{core::factory, UI::ViewManagement::InputPane,
              Win32::System::WinRT::IInputPaneInterop};
let pane: InputPane =
    unsafe { factory::<InputPane, IInputPaneInterop>()?.GetForWindow(hwnd)? };
// register pane.Showing / pane.Hiding -> pane.OccludedRect() -> bottom inset
let _ = pane.TryShow(); // on every touch or pen tap in a text field
```

winit already initialises the thread as a COM STA (`COINIT_APARTMENTTHREADED` in `window.rs`). Call `TryShow` only when the tap came from touch or pen, as Chromium does.

### A3. Why today's WebView2 app fails (hypotheses, not reproduced)

Chromium opts out of Windows' automatic display (the TSF flag above) and shows the keyboard itself. Verified in `content/browser/renderer_host/virtual_keyboard_controller_win.cc`, it calls `TryShow` only if the focus came from a user gesture, the last pointer was touch or pen, and its own cached "shown" flag is false; the call is then debounced 300 ms on a background thread.

- Programmatic focus never qualifies. The current app uses `autoFocus` (`AddCompetitorButton.tsx:187`, `SettingsButton.tsx:225`).
- If the cached flag goes stale, the next tap is skipped. This matches "tap several times".
- A rugged tablet may expose HID devices that count as keyboards. Firefox's source warns its detection fails when "devices which expose keyboard interfaces" are attached. Under "When no keyboard attached" that suppresses the keyboard.
- The WebView2 runtime updates itself, so behaviour changes without an app release. Reports: WebView2Feedback [#1887](https://github.com/MicrosoftEdge/WebView2Feedback/issues/1887), [#3493](https://github.com/MicrosoftEdge/WebView2Feedback/issues/3493), [#4746](https://github.com/MicrosoftEdge/WebView2Feedback/issues/4746), and [#5730](https://github.com/MicrosoftEdge/WebView2Feedback/issues/5730) (September 2026, open: runtime 153 freezes on focus changes when the app is the Windows shell; the reporter's dumps point at the touch keyboard text service).

### A4. Strategy comparison

| | Works when | Fails when | Verdict |
|---|---|---|---|
| (a) Auto-invoke | Toolkit meets undocumented UIA/TSF/caret rules | winit meets none by itself; Windows setting wrong | Reject |
| (b) Explicit `TryShow` per tap | Foreground, Windows agrees no keyboard is attached | "Best effort"; phantom keyboards; custom shell or kiosk without Explorer | Keep as the optional mode |
| (c) In-app keyboard | Always | Needs our own layout work | Default |

Starting points for (c): the `egui_keyboard` crate (0.8.0) or Slint's `examples/virtual_keyboard` with `TextInputInterface.text-input-focused`. Estonian layout support in either is unverified. A custom shell or kiosk mode is a further reason for (c): the Windows keyboard may not be available there at all.

### A5. Ten-minute tablet checklist

1. Note the "Show the touch keyboard" value. In Device Manager > Keyboards, list every entry.
2. Notepad: tap, type, dismiss, ten times. Failures here mean Windows or the tablet, not the app.
3. Set "Always", sign out and in, repeat step 2 and the current app.
4. Prototype exe with `TryShow` on tap, showing the return value and `OccludedRect`: twenty tap/dismiss cycles in portrait, twenty in landscape, rotate while open.
5. Prototype with the in-app keyboard and Windows set to "Never": confirm the Windows keyboard never appears.
6. Plug in a USB keyboard and repeat step 4.
7. Record `winver` and the Smart App Control state (Windows Security > App & browser control).

## Part B — Distribution and updates

### Recommendation (one club-controlled tablet)

1. **Unsigned single exe, manual first install, in-app self-update from the portal** verified with an Ed25519 key compiled into the app. Cost: nothing. Prepare the tablet once: Smart App Control **Off**, a Defender exclusion for the app folder, install into `%LOCALAPPDATA%\ORStart\` (no admin rights needed). Copy the first exe over on an exFAT USB stick (no prompt), or download it and choose More info > Run anyway once.
2. **Microsoft Store, MSIX, private audience**: free, and the only route that removes every warning including Smart App Control. Costs: MSIX packaging, certification for each update, a Microsoft account on the tablet, and update timing chosen by the Store. Take it only if Smart App Control must stay on or more tablets appear.
3. **Certum Open Source certificate** (EUR 49): satisfies Smart App Control and shows a publisher name. It does not remove the SmartScreen prompt for a low-volume app. Not worth it here.

### B1. What blocks an unsigned exe

| How the exe arrived | Mark of the Web | SmartScreen prompt |
|---|---|---|
| Browser download | Yes | Yes, once. Windows 11 removes the mark after the check. |
| ZIP extracted with Explorer | Yes | Yes |
| Copied from FAT32/exFAT USB | No (no alternate data streams) | No |
| Written by curl, PowerShell or our own app | No | No |

Source for all four rows: [Eric Lawrence, "Downloads and the Mark-of-the-Web"](https://textslashplain.com/2016/04/04/downloads-and-the-mark-of-the-web/), which also states "The `CreateProcess` API does not care about the MotW."

**So: an exe that our app downloads and starts gets no SmartScreen prompt.** Three exceptions:

- **Smart App Control**, when On, blocks unknown unsigned code whatever its origin: its "signature checks apply to all executable files, not just those downloaded from the Internet" ([Microsoft](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation)). It accepts only certificates from Trusted Root Program CAs, has no per-app exception, and since 2026 updates can be switched back on without reinstalling ([Microsoft support](https://support.microsoft.com/en-us/topic/what-is-smart-app-control-285ea03d-fa88-4d56-882e-6698afdb7003)). Evaluation mode can turn itself On, so set it Off explicitly.
- **Defender** machine-learning detections often flag fresh unsigned Rust binaries ([Rust forum](https://users.rust-lang.org/t/why-my-windows-defender-think-my-rust-file-is-trojan/111832)). Hence the folder exclusion.
- The "Choose where to get apps" setting can trigger reputation checks without the mark (Eric Lawrence, same blog).

### B2. Options for an individual in Estonia, late 2026

| Option | Cost and conditions | Removes warnings? |
|---|---|---|
| Microsoft Store, MSIX | Free individual account via storedeveloper.microsoft.com, ID plus selfie, hobby projects qualify ([docs](https://learn.microsoft.com/en-us/windows/apps/publish/partner-center/open-a-developer-account)). Store re-signs. Private audience by Microsoft-account email. | Yes, all |
| Microsoft Store, EXE/MSI | You must sign with a CA certificate and host the installer yourself | No gain |
| Azure Artifact Signing (was Trusted Signing) | USD 9.99/month. Individuals: USA and Canada only | Not available |
| Certum Open Source, cloud | EUR 49; subject "Open Source Developer, <name>" | SAC yes (inferred: Certum is a Trusted Root Program CA); SmartScreen only after reputation |
| OV / EV certificate | USD 150-300 / 400+ per year; EV lost instant reputation in 2024 | Same as Certum |
| SignPath Foundation | Free; needs a public OSI-licensed repo, automated build, MFA; publisher shown is "SignPath Foundation" | SAC yes; SmartScreen unverified |
| Self-signed, trusted on the tablet | Free | No for an exe: SmartScreen treats it as unsigned and SAC rejects it. Useful only for sideloaded MSIX. |
| winget | Needs a public manifest and installer URL | No benefit for one device (unverified) |

Costs and eligibility are from [Microsoft's code-signing options page](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options) (updated 2026-11-10) and [Certum's shop](https://shop.certum.eu/open-source-code-signing-on-simplysign.html).

### B3. Self-update design

1. **Publish.** GitHub Actions builds `orstart-<version>.exe` and signs it with minisign; the secret key lives in Actions secrets. The portal serves the exe, its `.minisig` and a small `latest` JSON.
2. **Download** only while online, on a worker thread, to `update\orstart-<version>.exe.part`. Verify with the `minisign-verify` crate (0.3.2, no dependencies) against the embedded public key. Refuse a version that is not newer. The trust anchor is the embedded key, not TLS or the portal.
3. **Self-test before swapping.** Run the new exe with `--selftest` (start, open the database read-only, exit 0, ten-second timeout). This catches a Defender or Smart App Control block while the old version is still installed.
4. **Apply only at app start or when staff tap "install"**, never during registration.
5. **Swap.** Windows refuses to overwrite a running exe but allows renaming it on the same volume: rename `orstart.exe` to `orstart.old.exe`, rename the new file to `orstart.exe`; if the second rename fails, rename back. Start the new exe and exit.
6. **Rollback.** The new version writes a "started fine" marker once the UI is up. Two starts without the marker swap `orstart.old.exe` back and blacklist that version; this check runs first thing in `main`, and a build that cannot start at all is caught by step 3. Keep one previous exe for a manual rollback button.
7. **Database.** Keep schema migrations additive, so the previous exe can still open the file.

The `self-replace` crate is not needed: it does the same two renames, then spawns a temporary copy of itself to delete the old exe, which removes the rollback copy (verified in 1.5.0 `windows.rs`).

## Not checked

- Nothing was run on Windows. `TryShow` on the Philips tablet, whether "Always" changes `TryShow`, the AccessKit route and the phantom-keyboard theory all need checklist A5.
- Stack Overflow, elevenforum and MSI support pages were unreachable, so the `ITipInvocation` GUIDs and `TouchKeyboardTapInvoke` values rest on community sources.
- Why the earlier desktop auto-update was reverted is unknown; check before rebuilding it.
