# Windows input layer

Notes for `crates/win` (wave 2, Tasks 39–42). The Task 39 spike has not run: there was no Windows machine. The code follows the plan's defaults, and the questions below stay open until someone measures them on real hardware (Task 45 is the latest point).

## Open spike questions (Task 39)

| # | Question | Default taken | What to measure |
|---|----------|---------------|-----------------|
| 1 | `WH_KEYBOARD_LL` callback latency at 8+ chars/s | Callback does no allocation, no UIA and no cross-process call; `SendInput` runs on a worker thread | p50/p99/max of the callback with a ring buffer, as the mac `perf` feature does. Target: p99 ≤ 1 ms |
| 2 | After the hook swallows a key and a worker calls `SendInput`, can later real keys reach the app before the replacement? | Assumed yes: "buffer and replay" (below) | Type `ghbdtn ` followed by fast keys (10+ chars/s, rollover) in Notepad, Word and Chrome with the replay queue disabled. Count reordered characters. If none are seen in 1000 switches, simplify Task 41 to a plain `SendInput` |
| 3 | `WM_INPUTLANGCHANGEREQUEST`: where it works, how fast `GetKeyboardLayout(thread)` follows | Wait up to 100 ms; on a miss emit `Event::SwitchFailed` and replace the text anyway | Per app: Notepad, Word, Chrome, Telegram Desktop, Windows Terminal, conhost (`cmd.exe`), VS Code, a UWP window (Settings). Record the delay in ms, or "no switch" |
| 4 | Private working set of a tray-only Tauri v2 process vs. a bare Win32 tray | Tauri v2 (owner decision, 2026-12-14) | Task Manager "Memory" column after 1 min idle: window never opened; window opened and closed. Threshold: Tauri ≤ 20 MB, else a Win32 tray plus a separate settings process |

## Buffer and replay (Task 41)

While a replacement is in flight, the hook swallows every real key event (down and up, modifiers included) and queues it as `(vk, scan, flags)`, at most 64. The worker sends the replacement (`SendInput`, tagged `TAG`), asks for the layout switch, waits for it, then sends the queued events with the `REPLAY` tag. Character keys go by scan code (`KEYEVENTF_SCANCODE`) so the new layout maps the physical key: QWERTZ Y is `VK_Z`, which under RU would type `я` instead of `н`. Everything else goes by VK: extended keys, Pause (scan 0x45 would come out as Num Lock), AltGr's fake Left Ctrl (scan 0x21D) and keys without a scan code. The hook feeds `REPLAY` events to the engine as user typing; a replayed key that triggers another replacement holds the rest of the batch again. A replacement may run up to 2 s (a long `key_delay_us` included). After that, or when the worker panics, the engine is reset and the held keys go out anyway: from the hook at its next key event, or from the worker after the panic. Only the wait for our own replayed events times out: if they are not back after 500 ms (another hook, such as PowerToys or AutoHotkey, swallowed or re-injected them), the hook stops waiting and replays the rest. On overflow the event passes straight through and the engine is reset. A key-up that passes this way first drops its key-downs from the queue, so a replayed key-down never arrives after its key-up and sticks. Bypassed and foreign injected events still update the modifier state. If `SendInput` sends fewer events than asked (UIPI, a desktop switch), the engine is reset and the hook stops waiting for the batch.

The per-app `key_delay_us` (Task 27) travels with each replacement job.

The layout wait (≤ 100 ms) is inside the hold, so the keys typed during a switch reach the app after it. That replaces the mac "retype in the cached layout" path.

## Hotkeys

Keycodes in `settings.toml` are macOS `kVK_*` on both platforms (`crates/win/src/keycodes.rs` maps PC scancodes to them). Modifier names: `cmd` = Win, `opt` = Alt, `ctrl` = Ctrl. Left Ctrl + Right Alt (AltGr) counts as `opt`.

Windows defaults replace the macOS ones, which use Ctrl+Alt (AltGr on PL and DE layouts). They are the `Settings::default()` of a Windows build (`cfg!(windows)`):

| Command | Default | Keys |
|---------|---------|------|
| Convert last word | `double:shift` | Shift, Shift |
| Convert selection | `shift+113` | Shift+Pause |
| Transliterate | `opt+107` | Alt+Scroll Lock |
| Toggle case | `opt+113` | Alt+Pause |
| Pause | `shift+107` | Shift+Scroll Lock |

Why these: Pause and Scroll Lock are Punto Switcher's keys, so users moving from it know them. Windows, Office, Chrome, Edge and Firefox bind nothing to them with Shift or Alt. Ctrl+Pause is Break in consoles, Ctrl+Scroll Lock can trigger a crash dump, and Win+Pause opens System, so none of those are used. Laptops without these keys need a rebind in settings.

Convert selection, transliterate and toggle case need a clipboard path on Windows. Tasks 40–42 do not include it, so these hotkeys are swallowed and do nothing for now.

## Password fields, elevated windows, apps (Task 42)

- App: `EVENT_SYSTEM_FOREGROUND` (out of context, on the hook thread) gives the lowercase exe name; for `applicationframehost.exe` the AUMID of the process owning the `Windows.UI.Core.CoreWindow` child. A change resets the engine.
- Password fields: a classic Edit (or RichEdit, WinForms TextBox) with `ES_PASSWORD` is checked in the hook, once per focused window. UI Automation focus events on an MTA thread cache `IsPassword` in an `AtomicBool`; the hook only reads it. `IsPassword` comes with the event through a cache request, which saves a cross-process call, but the flag can still arrive after the first keys in the field. When the hook then finds it set, it resets the engine with `Engine::on_secure`, which drops the word waiting to be learned, so it never reaches `learned.csv`. UIA runs only with `browser_passwords` on (default; "Распознавать поля пароля в браузерах" in the settings), and starts or stops when it changes.
- Elevated foreground app: `TokenElevation` of its process; a process or token we may not open counts as elevated. When Tab Switcher itself runs elevated, nothing counts as elevated. The engine pauses there and `Event::Elevated` drives the tray icon. It pauses in our own windows too (settings), which the foreground hook now reports. UIPI most likely keeps every key from our hook there, the Pause hotkey included.
- Missed input: the hook sees nothing on the secure desktop (Win+L, Ctrl+Alt+Del, UAC) or in elevated windows, so a modifier released there would stay held in its state. On `EVENT_SYSTEM_DESKTOPSWITCH`, on each foreground change and after a watchdog reinstall, the hook rebuilds the modifier state with `GetAsyncKeyState`, unless a replacement or replay is in flight. Caps Lock is read with `GetKeyState` only at start and on a desktop switch, because on the hook thread it may return a stale value. Otherwise the hook keeps its own tracked value.
- Watchdog: every 5 s it compares `GetLastInputInfo` with the time of the last key event of the hook and of the last Raw Input mouse event. If input is over 1 s newer than both, the hook is reinstalled. It skips the check on the secure desktop and with an elevated window in front.
- Mouse buttons arrive as Raw Input on a message-only window and reset the engine. `VK_PROCESSKEY` (IME) resets it too.

## Not covered without hardware

- Pause reaches the hook as scancode 0x45 without the extended flag, Num Lock with it. This is from documentation and not checked.
- The `REPLAY` ordering under real load, the watchdog under a real `LowLevelHooksTimeout`, and `WM_INPUTLANGCHANGEREQUEST` per app (questions 2 and 3).
- Whether `OpenProcessToken` really fails for an elevated app of the same user (then "elevated" is right for the wrong reason), and UIA `IsPassword` latency in Chrome, Edge and Firefox.
- Whether the hook really gets no keys in elevated windows, and the modifier resync after Win+L and UAC.
- Whether `GetKeyState(VK_CAPITAL)` on the hook thread gives the right toggle at start and after a desktop switch, and whether Caps Lock toggled in an elevated window leaves the tracked value wrong until then.
- AltGr characters: the key map has two levels (none, Shift). A third level waits for Task 36.
