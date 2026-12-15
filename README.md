<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/wordmark-dark.svg">
  <img src="assets/readme/wordmark-light.svg" width="420" height="72" alt="Tab Switcher">
</picture>

<h3>Typed <code>ghbdtn</code> and meant <code>привет</code>? Tab Switcher fixes the word as you type.</h3>

A free, open-source Punto Switcher alternative. It retypes words entered in the wrong keyboard layout and switches the layout for you.<br>
Seven languages, on-device learning, no telemetry. Rust core, native SwiftUI app for macOS, Windows in beta.

[![Latest release](https://img.shields.io/github/v/release/vengeoff/tab-switcher?sort=semver&color=0b57c9)](https://github.com/vengeoff/tab-switcher/releases/latest)
[![CI](https://github.com/vengeoff/tab-switcher/actions/workflows/ci.yml/badge.svg)](https://github.com/vengeoff/tab-switcher/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/github/license/vengeoff/tab-switcher?color=15171a)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-macOS%2014%2B%20%7C%20Windows%20beta-15171a)](#install)
[![Languages](https://img.shields.io/badge/languages-7-15171a)](#languages)

**English** · [Русский](README.ru.md) · [Українська](README.uk.md) · [Deutsch](README.de.md) · [Polski](README.pl.md)

[**Download for macOS**](https://github.com/vengeoff/tab-switcher/releases/latest) · [Windows beta](#windows-beta) · [Website](https://vengeoff.github.io/tab-switcher/)

<sub>A project by <a href="https://tabdev.ru">TabDev</a></sub>

</div>

## See it work

<p align="center">
  <img src="assets/readme/demo.svg" width="760" alt="The word ghbdtn is typed in the English layout. After Space it is retyped as привет and the layout indicator changes from EN to RU.">
</p>

You type in the wrong layout and press Space. Tab Switcher erases `ghbdtn`, types `привет` and switches the layout to Russian, so the next word comes out right. Double Shift undoes the fix. With reduced motion turned on in your system, the picture above stays still.

## What's new in 0.2.0

- **Five more languages.** Ukrainian, Belarusian, Kazakh, German and Polish join Russian and English. See [which pairs switch on their own](#languages).
- **Smarter corrections.** Typo tolerance, a language hint from the previous word, retroactive fixes of short words (`z ghbdtn` → `я привет`), and URLs, paths, e-mails and identifiers are left alone.
- **Learning that adapts.** Per-pair thresholds tuned by your undos and manual fixes, per-app profiles, "learn from my text", and an optional hint when it is unsure.
- **Windows beta.** The same Rust core with a keyboard hook and a tray app.

## Features

| | What it does |
|---|---|
| Fix on the fly | Retypes the word after Space, punctuation or Enter, and switches the layout. Can also fix mid-word when the layout is clearly wrong. |
| Leaves doubt alone | When unsure, it keeps the word as typed: a wrong fix costs more than a missed one. |
| Code and links stay intact | `https://…`, `~/projects`, `user@mail.com`, `getValue`, `OAuth2` are never converted. |
| Typo tolerance | A word one keyboard slip away from a common word still gets fixed, and a typo typed in the right layout is not turned into junk. |
| Short words | `z ghbdtn` → `я привет`: a short word is fixed together with the next one once that one makes the language clear. |
| Context | The language of the previous word tips the balance for the next one. |
| Hotkeys | Double Shift fixes or reverts the last word. Separate hotkeys fix the selection, transliterate it, change its case, or pause. |
| Per-app profiles | Auto, hotkey only, or off, per app. Terminals and code editors start in strict mode: no mid-word switching and a higher bar. |
| Learning | Two undos of a fix and it stops fixing that word. Two manual fixes and it starts. Names and jargon you keep typing become known words. |
| Adaptive thresholds | Each language pair gets bolder or more careful based on how often you undo it or fix words by hand. |
| Learn from my text | Pick a `.txt` file: words that are missing from the dictionary and appear at least twice are added to your vocabulary. The text itself is not kept. |
| Low-confidence hint | Optional, off by default. When a word almost qualified, the menu bar icon shows the other language for 1.5 s; double Shift converts it. |
| Autoreplace and exceptions | `спс` → `спасибо`. Words it never touches (`ssh`, `npm`, `kubectl`). Pauses in password fields. |
| Plain files | Exceptions, autoreplace and learned words import and export as TXT and CSV, with a per-line error report. |

## Languages

Russian, English, Ukrainian, Belarusian, Kazakh, German and Polish. Up to four can be active at once, one layout per language. Layout variants such as ABC, US, Russian and Russian PC are read from the layouts installed on your machine. By default it takes the installed languages that switch automatically with each other, starting from English, usually English and Russian; hotkey-only languages are turned on by hand in Settings.

Pairs with different scripts (Cyrillic and Latin) give clear junk when typed in the wrong layout, so they can switch automatically. When two languages share a script or most of their words, a mistake is hard to tell from a real word: such pairs work by hotkey only (double Shift), and they never switch on their own. Each pair gets its mode from its own evaluation run, and a pair that misses the quality bar ships as hotkey only.

| Pair | Mode |
|---|---|
| English ↔ Russian | Automatic |
| English ↔ Ukrainian | Automatic |
| English ↔ Belarusian | Automatic |
| English ↔ Kazakh | Hotkey only |
| English ↔ German | Hotkey only |
| English ↔ Polish | Hotkey only |
| Russian ↔ Ukrainian | Hotkey only |
| Russian ↔ German | Automatic |
| Russian ↔ Polish | Automatic |
| Any other pair | Hotkey only |

## Accuracy and speed

Measured on the evaluation sets in this repository, Russian and English, release build on an Apple M1 Pro. Method and raw tables: [docs/eval.md](docs/eval.md) and [docs/perf.md](docs/perf.md).

| Measure | Result |
|---|---|
| Word-level eval, 3 201 words | precision 100%, recall 98.0% |
| 26 009 words of real sentences typed in the right layout | 0 words changed |
| The same sentences typed in the wrong layout | 94.3% fixed, 0 words broken |
| The same, with a typo in 3% of the words | precision 99.5%, recall 96.8% |
| 624 URLs, e-mails, paths and code tokens | 0 broken |
| Key handling in the core (in-process benchmark) | p99 about 4.4 µs |
| Word boundary decision, typo search included | p99 9 to 13 µs |
| Memory, macOS app with the core running | about 28 MB (estimate) |
| Idle CPU | 0.0% |

Per-pair precision and recall, with two and with three active languages: [docs/eval.md](docs/eval.md#per-pair). Windows has not been measured yet.

## Compared with Punto Switcher and Caramba Switcher

| | Tab Switcher | Punto Switcher | Caramba Switcher |
|---|---|---|---|
| Platforms | macOS 14+ (Apple Silicon), Windows beta | Windows, macOS | Windows, macOS |
| Price | Free | Free | Classic (Windows) is free; Pro costs 499 ₽ a year after a 3-day trial |
| Source code | Open, MIT | Closed | Not published |
| Languages listed on the official site | 7 | Russian, English | Russian, English (Pro) |
| Learns from your corrections | Yes, on your device; the list is visible, exportable and deletable | No (Mac version) | Yes |
| Import and export of dictionaries | TXT and CSV | No (Mac version) | Not mentioned on the official site |
| Network | None in the core; only the update check | Closed source, cannot be verified | Pro updates its language model weekly; the Corporate edition works offline |

Based on the official sites of [Punto Switcher](https://yandex.ru/soft/punto/) and [Caramba Switcher](https://caramba-switcher.com/), checked in December 2026. If something is out of date, please [open an issue](https://github.com/vengeoff/tab-switcher/issues).

## Install

### macOS

Requires macOS 14 (Sonoma) or later on Apple Silicon (M1 or newer). Intel Macs are not supported.

1. **Download** `TabSwitcher-<version>.dmg` from [Releases](https://github.com/vengeoff/tab-switcher/releases/latest), open it and drag Tab Switcher to Applications.
2. **Open it the first time.** The build is not notarized, so a double click is blocked. Right-click Tab Switcher.app in Applications, choose Open, then Open again. On macOS 15 and later, if there is no Open button, go to System Settings → Privacy & Security and click Open Anyway. This is needed once per version.
3. **Grant two permissions** in System Settings → Privacy & Security. The app's permission window opens the right panes and closes itself once both are on.
   - **Input Monitoring**, to see keystrokes and notice a word in the wrong layout. Keystrokes are not stored or sent anywhere.
   - **Accessibility**, to erase the word, type the fixed one, and read the selection for the selection hotkeys.
4. **Check your layouts.** Enable the layouts for your languages in System Settings → Keyboard → Input Sources: Tab Switcher works with the layouts enabled there. Type `ghbdtn` and a space.

Because the build is not signed with a Developer ID, macOS may ask for both permissions again after an update.

Homebrew: the cask template is in [packaging/homebrew](packaging/homebrew/tab-switcher.rb); the tap is not published yet.

### Windows (beta)

Requires Windows 10 22H2 or Windows 11, x64 and ARM64.

1. **Download** `TabSwitcher-<version>-x64-setup.exe` (`-arm64-setup.exe` on ARM64) from [Releases](https://github.com/vengeoff/tab-switcher/releases/latest). It installs for the current user and does not need admin rights.
2. **Get past SmartScreen.** The installer is not signed yet, so Windows shows "Windows protected your PC". Click More info, then Run anyway. Some antivirus programs flag any app that combines a keyboard hook with typed input; the full source is here to check.
3. **Find the tray icon.** Settings open from it. Data lives in `%APPDATA%\TabSwitcher\`.

What the beta lacks: the selection hotkeys (fix selection, transliterate, change case) do nothing yet, and memory and latency on Windows are not measured. Notes on the input layer: [docs/windows.md](docs/windows.md). Bug reports with the app name and your layouts help a lot.

## Hotkeys

| Action | macOS | Windows beta |
|---|---|---|
| Fix the last word, or undo the fix | <kbd>⇧</kbd> <kbd>⇧</kbd> | <kbd>Shift</kbd> <kbd>Shift</kbd> |
| Fix the selected text | <kbd>⌥</kbd><kbd>⇧</kbd><kbd>Space</kbd> | not yet |
| Transliterate the selection | <kbd>⌃</kbd><kbd>⌥</kbd><kbd>T</kbd> | not yet |
| Change the case of the selection | <kbd>⌃</kbd><kbd>⌥</kbd><kbd>C</kbd> | not yet |
| Pause and resume | <kbd>⌃</kbd><kbd>⌥</kbd><kbd>P</kbd> | <kbd>Shift</kbd><kbd>Scroll Lock</kbd> |

All hotkeys can be changed in Settings.

## Import and export

Your lists are plain UTF-8 files, in `~/Library/Application Support/TABswitcher/` on macOS and `%APPDATA%\TabSwitcher\` on Windows. Windows line endings and a BOM are accepted. Import merges or replaces and reports how many lines were added, how many were duplicates, and which lines had errors.

| File | Format | Example |
|---|---|---|
| `exceptions.txt` | one word per line, `#` starts a comment | `ssh` |
| `autoreplace.csv` | CSV with header `from,to` | `спс,спасибо` |
| `learned.csv` | CSV with header `word,lang,count`, `lang` is a language code such as `ru`, `en`, `uk` | `kubectl,en,4` |
| `stats.csv` | counts per language pair for adaptive thresholds, header `from,to,switches,undos,manual,shift`, no words | `en,ru,120,1,3,0` |

## Privacy

- Keystrokes are never logged, stored or sent anywhere.
- In memory it keeps the current and previous word, a short list of recent fixes for the menu and, while learning is on, counters of unknown words.
- On disk it keeps only your lists, learned words and per-pair counts. "Learn from my text" keeps the words it adds and drops the text.
- Excluded apps and password fields are not processed. On Windows, elevated (admin) windows are skipped too.
- The core makes no network requests. The only exception is the update check in release builds that ship with an updater. On macOS you can turn it off; the Windows beta, when built with the updater, has a "Check for updates" switch in the tray settings, on by default, and nothing goes online when it is off. A found update is installed only after you click "Update". Builds from source have no updater at all.

A letters-only password typed into a field that is not marked as a password field can end up in `learned.csv`, like any other repeated unknown word. You can view, export or delete the list, or turn learning off. Full text: [privacy policy](https://vengeoff.github.io/tab-switcher/privacy.html) (in Russian).

## How it works

```mermaid
flowchart LR
    key([Key press]) --> hook["Event tap on macOS<br/>keyboard hook on Windows"]
    hook --> core["Rust core<br/>detector, context, learning"]
    core -->|wrong layout| fix["Erase, retype,<br/>switch layout"]
    core -->|right or unsure| keep([Leave as typed])
    files[("TXT and CSV files<br/>on your device")] <--> core
```

For every word the core compares how it reads as typed and in each other active layout, using word frequencies and character trigrams. It switches only when one reading clearly wins, and it learns from what you undo and fix. The core is plain Rust with no OS dependencies and is unit-tested on macOS and Windows CI. The macOS app talks to it through UniFFI; the Windows tray app calls it directly.

```
crates/core/          detection, engine, learning, storage, import/export (no OS APIs)
crates/core/tests/    word-level and phrase-level eval
crates/mac/           event tap, injection, input sources, UniFFI export
crates/win/           keyboard hook, injection, layouts
tools/build-models/   builds the dictionaries and trigram models
assets/models/        generated models (CC BY-SA 4.0)
app/                  SwiftUI app, generated with XcodeGen
app-win/              Windows tray app (Tauri)
site/                 the website, deployed to GitHub Pages
```

## Build from source

Needs Rust (stable, via rustup). The macOS app also needs Xcode 26 or newer and [XcodeGen](https://github.com/yonaskolb/XcodeGen).

```sh
cargo build --workspace
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

```sh
brew install xcodegen
cd app && xcodegen generate
xcodebuild -project TABswitcher.xcodeproj -scheme TABswitcher -configuration Debug \
  -destination 'platform=macOS,arch=arm64' build
```

The Xcode project is generated from `app/project.yml` and is not committed. Local builds are signed ad hoc, so macOS asks for permissions again after every rebuild; to avoid that, put your own signing identity in the git-ignored `app/Config/Local.xcconfig` (see `app/Config/Signing.xcconfig`). Internal names keep the old `TABswitcher` spelling on purpose; releases are described in [docs/RELEASING.md](docs/RELEASING.md).

Try the input layer on macOS without the app (grant Accessibility and Input Monitoring to your terminal first):

```sh
cargo run -p tabswitcher-mac --example tap -- /tmp/ts
```

## Contributing

Issues and pull requests are welcome. Before a PR, run `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`. Changes to the detector must keep the eval bars and print the report:

```sh
cargo test --release -p tabswitcher-core --test eval -- --nocapture
cargo test --release -p tabswitcher-core --test eval_engine -- --nocapture
```

Good first contributions:

- Add misfixed or missed words to `crates/core/tests/data/eval.tsv` (format: `lang`, `typed`, `switch` or `keep`, source).
- Try the Windows beta in your apps and report where the layout does not switch or keys arrive out of order.
- Run the real-tap measurement from [docs/perf.md](docs/perf.md) on your Mac and report the numbers.
- Extend the default exception lists in `assets/defaults/`.
- Improve a translation of this README.

## License

Code: [MIT](LICENSE).

The language models in `assets/models/` are licensed under [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/) and derived from:

- [FrequencyWords](https://github.com/hermitdave/FrequencyWords) by Hermit Dave, built from OpenSubtitles data (CC BY-SA 4.0);
- Belarusian and Kazakh [Wikipedia](https://dumps.wikimedia.org/) dumps (CC BY-SA 4.0).

Evaluation sentences come from [Tatoeba](https://tatoeba.org) (CC BY 2.0 FR) and are not shipped in the app. Details: [assets/models/ATTRIBUTION.md](assets/models/ATTRIBUTION.md) and [crates/core/tests/data/ATTRIBUTION.md](crates/core/tests/data/ATTRIBUTION.md).

Punto Switcher and Caramba Switcher are trademarks of their owners. Tab Switcher is not affiliated with them.

Thanks to [Sparkle](https://sparkle-project.org), [UniFFI](https://github.com/mozilla/uniffi-rs), [fst](https://github.com/BurntSushi/fst), [Tauri](https://tauri.app) and [XcodeGen](https://github.com/yonaskolb/XcodeGen).
