<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/wordmark-dark.svg">
  <img src="assets/readme/wordmark-light.svg" width="420" height="72" alt="Tab Switcher">
</picture>

<h3>Ausgetippt <code>ghbdtn</code>, gemeint <code>привет</code>? Tab Switcher korrigiert das Wort schon beim Tippen.</h3>

Eine kostenlose Open-Source-Alternative zu Punto Switcher. Sie tippt Wörter neu, die im falschen Layout eingegeben wurden, und schaltet das Layout für dich um.<br>
Sieben Sprachen, Lernen auf dem Gerät, keine Telemetrie. Rust-Kern, native SwiftUI-App für macOS, Windows in der Beta.

[![Latest release](https://img.shields.io/github/v/release/vengeoff/tab-switcher?sort=semver&color=0b57c9)](https://github.com/vengeoff/tab-switcher/releases/latest)
[![CI](https://github.com/vengeoff/tab-switcher/actions/workflows/ci.yml/badge.svg)](https://github.com/vengeoff/tab-switcher/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/github/license/vengeoff/tab-switcher?color=15171a)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-macOS%2014%2B%20%7C%20Windows%20beta-15171a)](#install)
[![Languages](https://img.shields.io/badge/languages-7-15171a)](#languages)

[English](README.md) · [Русский](README.ru.md) · [Українська](README.uk.md) · **Deutsch** · [Polski](README.pl.md)

[**Für macOS herunterladen**](https://github.com/vengeoff/tab-switcher/releases/latest) · [Windows (Beta)](#windows-beta) · [Website](https://vengeoff.github.io/tab-switcher/)

<sub>Ein Projekt von <a href="https://tabdev.ru">TabDev</a></sub>

</div>

## So sieht das aus

<p align="center">
  <img src="assets/readme/demo.svg" width="760" alt="Das Wort ghbdtn wird im englischen Layout getippt. Nach dem Leerzeichen wird es als привет neu getippt, und die Layout-Anzeige wechselt von EN auf RU.">
</p>

Du tippst im falschen Layout und drückst die Leertaste. Tab Switcher löscht `ghbdtn`, tippt `привет` und schaltet das Layout auf Russisch um, damit das nächste Wort stimmt. Ein doppeltes Shift macht die Korrektur rückgängig. Mit aktivierter Reduzierung von Bewegung im System bleibt die Grafik oben unbewegt.

## Neu in 0.2.0

- **Fünf neue Sprachen.** Ukrainisch, Belarussisch, Kasachisch, Deutsch und Polnisch kommen zu Russisch und Englisch hinzu. Siehe, [welche Paare automatisch umschalten](#languages).
- **Klügere Korrekturen.** Toleranz für Tippfehler, ein Sprachhinweis aus dem vorherigen Wort, nachträgliche Korrektur kurzer Wörter (`z ghbdtn` → `я привет`), und URLs, Pfade, E-Mails und Bezeichner bleiben unverändert.
- **Lernen, das sich anpasst.** Schwellenwerte je Sprachpaar, abgestimmt auf deine Rücknahmen und manuellen Korrekturen, Profile pro App, „Aus meinem Text lernen“ und ein optionaler Hinweis, wenn die App unsicher ist.
- **Windows (Beta).** Derselbe Rust-Kern mit einem Tastatur-Hook und einer Tray-App.

## Funktionen

| | Was es tut |
|---|---|
| Korrektur im Fluss | Tippt das Wort nach Leerzeichen, Satzzeichen oder Enter neu und schaltet das Layout um. Kann auch mitten im Wort korrigieren, wenn das Layout eindeutig falsch ist. |
| Lässt Zweifelsfälle in Ruhe | Bei Unsicherheit bleibt das Wort wie getippt: eine falsche Korrektur kostet mehr als eine verpasste. |
| Code und Links bleiben unverändert | `https://…`, `~/projects`, `user@mail.com`, `getValue`, `OAuth2` werden nie umgewandelt. |
| Toleranz für Tippfehler | Ein Wort, das vom gängigen Wort nur um einen Tastendreher entfernt ist, wird trotzdem korrigiert, und ein Tippfehler im richtigen Layout wird nicht zu Müll. |
| Kurze Wörter | `z ghbdtn` → `я привет`: Ein kurzes Wort wird zusammen mit dem nächsten korrigiert, sobald dieses die Sprache eindeutig macht. |
| Kontext | Die Sprache des vorherigen Wortes gibt dem nächsten den Ausschlag. |
| Tastenkürzel | Doppeltes Shift korrigiert oder macht das letzte Wort rückgängig. Eigene Tastenkürzel korrigieren die Auswahl, transliterieren sie, ändern die Groß-/Kleinschreibung oder pausieren. |
| Profile pro App | Automatisch, nur per Tastenkürzel oder aus, je App. Terminals und Code-Editoren starten im strikten Modus: kein Umschalten mitten im Wort und eine höhere Hürde. |
| Lernen | Zwei Rücknahmen einer Korrektur, und das Wort wird nicht mehr korrigiert. Zwei manuelle Korrekturen, und es wird wieder korrigiert. Namen und Fachbegriffe, die du immer wieder tippst, werden zu bekannten Wörtern. |
| Adaptive Schwellenwerte | Jedes Sprachpaar wird je nach Häufigkeit deiner Rücknahmen und manuellen Korrekturen mutiger oder vorsichtiger. |
| Aus meinem Text lernen | Wähle eine `.txt`-Datei: Wörter, die im Wörterbuch fehlen und mindestens zweimal vorkommen, werden deinem Wortschatz hinzugefügt. Der Text selbst wird nicht gespeichert. |
| Hinweis bei geringer Sicherheit | Optional, standardmäßig aus. Wenn ein Wort fast die Bedingungen erfüllt, zeigt das Menüleistensymbol 1,5 s lang die andere Sprache; doppeltes Shift wandelt das Wort um. |
| Automatische Ersetzung und Ausnahmen | `спс` → `спасибо`. Wörter, die nie angefasst werden (`ssh`, `npm`, `kubectl`). Pausiert in Passwortfeldern. |
| Einfache Dateien | Ausnahmen, automatische Ersetzungen und gelernte Wörter werden als TXT und CSV importiert und exportiert, mit einem Fehlerbericht pro Zeile. |

<a id="languages"></a>

## Sprachen

Russisch, Englisch, Ukrainisch, Belarussisch, Kasachisch, Deutsch und Polnisch. Bis zu vier können gleichzeitig aktiv sein, jeweils mit einem Layout pro Sprache. Layoutvarianten wie ABC, US, Russian und Russian PC werden aus den auf deinem Rechner installierten Layouts gelesen. Standardmäßig sind die installierten Sprachen aktiv, die automatisch miteinander wechseln, beginnend mit Englisch, meist Englisch und Russisch; Sprachen nur per Tastenkürzel werden in den Einstellungen von Hand eingeschaltet.

Paare mit unterschiedlichen Schriften (kyrillisch und lateinisch) ergeben in der falschen Belegung eindeutigen Unsinn und können deshalb automatisch umschalten. Teilen sich zwei Sprachen eine Schrift oder den größten Teil ihrer Wörter, ist ein Fehler von einem echten Wort kaum zu unterscheiden: Solche Paare funktionieren nur per Tastenkürzel (doppeltes Shift) und schalten nie von selbst um. Den Modus jedes Paares bestimmt sein eigener Auswertungslauf, und ein Paar, das die Qualitätsschwelle verfehlt, wird nur mit Tastenkürzel ausgeliefert.

| Paar | Modus |
|---|---|
| Englisch ↔ Russisch | Automatisch |
| Englisch ↔ Ukrainisch | Automatisch |
| Englisch ↔ Belarussisch | Automatisch |
| Englisch ↔ Kasachisch | Nur per Tastenkürzel |
| Englisch ↔ Deutsch | Nur per Tastenkürzel |
| Englisch ↔ Polnisch | Nur per Tastenkürzel |
| Russisch ↔ Ukrainisch | Nur per Tastenkürzel |
| Russisch ↔ Deutsch | Automatisch |
| Russisch ↔ Polnisch | Automatisch |
| Jedes andere Paar | Nur per Tastenkürzel |

## Genauigkeit und Geschwindigkeit

Gemessen an den Bewertungsdatensätzen in diesem Repository, Russisch und Englisch, Release-Build auf einem Apple M1 Pro. Methode und Rohtabellen: [docs/eval.md](docs/eval.md) und [docs/perf.md](docs/perf.md).

| Messung | Ergebnis |
|---|---|
| Bewertung auf Wortebene, 3 201 Wörter | Präzision 100 %, Trefferquote 98,0 % |
| 26 009 Wörter aus echten Sätzen, in der richtigen Layout-Belegung getippt | 0 Wörter geändert |
| Dieselben Sätze in der falschen Belegung | 94,3 % korrigiert, 0 Wörter beschädigt |
| Dasselbe mit Tippfehlern in 3 % der Wörter | Präzision 99,5 %, Trefferquote 96,8 % |
| 624 URLs, E-Mail-Adressen, Pfade und Code-Tokens | 0 beschädigt |
| Tastenverarbeitung im Kern (Benchmark im Prozess) | p99 etwa 4,4 µs |
| Entscheidung über Wortgrenzen inklusive Tippfehlersuche | p99 9 bis 13 µs |
| Speicher, macOS-App mit laufendem Kern | etwa 28 MB (Schätzung) |
| CPU im Leerlauf | 0,0 % |

Precision und Recall je Sprachpaar, mit zwei und mit drei aktiven Sprachen: [docs/eval.md](docs/eval.md#per-pair). Windows wurde noch nicht gemessen.

## Im Vergleich mit Punto Switcher und Caramba Switcher

| | Tab Switcher | Punto Switcher | Caramba Switcher |
|---|---|---|---|
| Plattformen | macOS 14+ (Apple Silicon), Windows (Beta) | Windows, macOS | Windows, macOS |
| Preis | Kostenlos | Kostenlos | Classic (Windows) ist kostenlos; Pro kostet 499 ₽ pro Jahr nach einer 3-tägigen Testphase |
| Quellcode | Offen, MIT | Geschlossen | Nicht veröffentlicht |
| Auf der offiziellen Website genannte Sprachen | 7 | Russisch, Englisch | Russisch, Englisch (Pro) |
| Lernt aus deinen Korrekturen | Ja, auf deinem Gerät; die Liste ist sichtbar, exportierbar und löschbar | Nein (Mac-Version) | Ja |
| Import und Export von Wörterbüchern | TXT und CSV | Nein (Mac-Version) | Auf der offiziellen Website nicht erwähnt |
| Netzwerk | Im Kern keines; nur die Update-Prüfung | Geschlossener Quellcode, nicht überprüfbar | Pro aktualisiert sein Sprachmodell wöchentlich; die Corporate-Edition funktioniert offline |

Grundlage sind die offiziellen Websites von [Punto Switcher](https://yandex.ru/soft/punto/) und [Caramba Switcher](https://caramba-switcher.com/), Stand Dezember 2026. Falls etwas veraltet ist, [erstelle bitte ein Issue](https://github.com/vengeoff/tab-switcher/issues).

<a id="install"></a>

## Installation

### macOS

Benötigt macOS 14 (Sonoma) oder neuer auf Apple Silicon (M1 oder neuer). Intel-Macs werden nicht unterstützt.

1. **Lade** `TabSwitcher-<version>.dmg` von [Releases](https://github.com/vengeoff/tab-switcher/releases/latest) herunter, öffne es und ziehe Tab Switcher in den Ordner „Programme“.
2. **Beim ersten Start öffnen.** Der Build ist nicht notarisiert, deshalb wird ein Doppelklick blockiert. Klicke mit der rechten Maustaste auf Tab Switcher.app im Ordner „Programme“, wähle „Öffnen“ und dann noch einmal „Öffnen“. Unter macOS 15 und neuer, falls kein Button „Öffnen“ erscheint, gehe zu Systemeinstellungen → Datenschutz & Sicherheit und klicke auf „Trotzdem öffnen“. Das ist pro Version einmal nötig.
3. **Zwei Berechtigungen erteilen** unter Systemeinstellungen → Datenschutz & Sicherheit. Das Berechtigungsfenster der App öffnet die richtigen Bereiche und schließt sich selbst, sobald beide aktiv sind.
   - **Eingabeüberwachung**, um Tastenanschläge zu sehen und ein Wort in der falschen Belegung zu erkennen. Tastenanschläge werden nicht gespeichert oder irgendwohin gesendet.
   - **Bedienungshilfen**, um das Wort zu löschen, das korrigierte zu tippen und die Auswahl für die Tastenkürzel der Auswahl zu lesen.
4. **Prüfe deine Layouts.** Aktiviere die Layouts für deine Sprachen unter Systemeinstellungen → Tastatur → Eingabequellen: Tab Switcher arbeitet mit den dort aktivierten Layouts. Tippe `ghbdtn` und ein Leerzeichen.

Da der Build nicht mit einer Developer ID signiert ist, fragt macOS nach einem Update möglicherweise beide Berechtigungen erneut ab.

Homebrew: Die Cask-Vorlage liegt in [packaging/homebrew](packaging/homebrew/tab-switcher.rb); der Tap ist noch nicht veröffentlicht.

<a id="windows-beta"></a>

### Windows (Beta)

Benötigt Windows 10 22H2 oder Windows 11, x64 oder ARM64.

1. **Lade** `TabSwitcher-<version>-x64-setup.exe` (auf ARM64 `-arm64-setup.exe`) von [Releases](https://github.com/vengeoff/tab-switcher/releases/latest) herunter. Die Installation erfolgt für den aktuellen Benutzer und braucht keine Administratorrechte.
2. **SmartScreen überwinden.** Der Installer ist noch nicht signiert, deshalb zeigt Windows „Windows hat Ihren PC geschützt“ (Windows protected your PC). Klicke auf „Weitere Informationen“ und dann auf „Trotzdem ausführen“. Manche Antivirenprogramme markieren jede App, die einen Tastatur-Hook mit eingegebenem Text kombiniert. Der vollständige Quellcode liegt hier zur Prüfung bereit.
3. **Finde das Symbol im Infobereich.** Von dort öffnen sich die Einstellungen. Die Daten liegen in `%APPDATA%\TabSwitcher\`.

Was der Beta fehlt: Die Tastenkürzel für Auswahl (Auswahl korrigieren, transliterieren, Groß-/Kleinschreibung ändern) funktionieren noch nicht, und Speicherbedarf und Latenz unter Windows sind nicht gemessen. Hinweise zur Eingabeschicht: [docs/windows.md](docs/windows.md). Fehlerberichte mit dem Namen der App und deinen Layouts helfen sehr.

## Tastenkürzel

| Aktion | macOS | Windows (Beta) |
|---|---|---|
| Letztes Wort korrigieren oder die Korrektur rückgängig machen | <kbd>⇧</kbd> <kbd>⇧</kbd> | <kbd>Shift</kbd> <kbd>Shift</kbd> |
| Markierten Text korrigieren | <kbd>⌥</kbd><kbd>⇧</kbd><kbd>Space</kbd> | noch nicht |
| Auswahl transliterieren | <kbd>⌃</kbd><kbd>⌥</kbd><kbd>T</kbd> | noch nicht |
| Groß-/Kleinschreibung der Auswahl ändern | <kbd>⌃</kbd><kbd>⌥</kbd><kbd>C</kbd> | noch nicht |
| Pausieren und fortsetzen | <kbd>⌃</kbd><kbd>⌥</kbd><kbd>P</kbd> | <kbd>Shift</kbd><kbd>Scroll Lock</kbd> |

Alle Tastenkürzel lassen sich in den Einstellungen ändern.

## Import und Export

Deine Listen sind einfache UTF-8-Dateien, unter `~/Library/Application Support/TABswitcher/` auf macOS und `%APPDATA%\TabSwitcher\` auf Windows. Zeilenenden im Windows-Format und eine BOM werden akzeptiert. Der Import führt zusammen oder ersetzt und meldet, wie viele Zeilen hinzugefügt wurden, wie viele Duplikate waren und in welchen Zeilen Fehler auftraten.

| Datei | Format | Beispiel |
|---|---|---|
| `exceptions.txt` | ein Wort pro Zeile, `#` leitet einen Kommentar ein | `ssh` |
| `autoreplace.csv` | CSV mit Kopfzeile `from,to` | `спс,спасибо` |
| `learned.csv` | CSV mit Kopfzeile `word,lang,count`, `lang` ist ein Sprachcode wie `ru`, `en`, `uk` | `kubectl,en,4` |
| `stats.csv` | Zähler je Sprachpaar für adaptive Schwellenwerte, Kopfzeile `from,to,switches,undos,manual,shift`, ohne Wörter | `en,ru,120,1,3,0` |

## Datenschutz

- Tastenanschläge werden nie protokolliert, gespeichert oder irgendwohin gesendet.
- Im Arbeitsspeicher hält es das aktuelle und das vorherige Wort, eine kurze Liste der letzten Korrekturen für das Menü und, solange das Lernen aktiv ist, Zähler für unbekannte Wörter.
- Auf der Festplatte speichert es nur deine Listen, gelernten Wörter und Zähler je Sprachpaar. „Aus meinem Text lernen“ behält die hinzugefügten Wörter und verwirft den Text.
- Ausgeschlossene Apps und Passwortfelder werden nicht verarbeitet. Unter Windows werden außerdem Fenster mit erhöhten Rechten (Administrator) übersprungen.
- Der Kern stellt keine Netzwerkanfragen. Die einzige Ausnahme ist die Update-Prüfung in Release-Builds mit eingebautem Updater. Unter macOS lässt sie sich abschalten; die Windows-Beta hat, wenn sie mit Updater gebaut ist, in den Tray-Einstellungen den Schalter „Nach Updates suchen“, standardmäßig an; ist er aus, geht nichts ins Netz. Ein gefundenes Update wird erst nach einem Klick auf „Aktualisieren“ installiert. Builds aus dem Quellcode haben gar keinen Updater.

Ein Passwort aus reinen Buchstaben, das in einem Feld ohne Passwort-Markierung getippt wurde, kann wie jedes andere wiederholte unbekannte Wort in `learned.csv` landen. Du kannst die Liste ansehen, exportieren oder löschen oder das Lernen ausschalten. Vollständiger Text: [Datenschutzerklärung](https://vengeoff.github.io/tab-switcher/privacy.html) (auf Russisch).

## So funktioniert es

```mermaid
flowchart LR
    key([Key press]) --> hook["Event tap on macOS<br/>keyboard hook on Windows"]
    hook --> core["Rust core<br/>detector, context, learning"]
    core -->|wrong layout| fix["Erase, retype,<br/>switch layout"]
    core -->|right or unsure| keep([Leave as typed])
    files[("TXT and CSV files<br/>on your device")] <--> core
```

Für jedes Wort vergleicht der Kern, wie es in der getippten und in jeder anderen aktiven Belegung wirkt, anhand von Wortfrequenzen und Zeichen-Trigrammen. Umgeschaltet wird nur, wenn eine Lesart klar gewinnt, und er lernt aus dem, was du rückgängig machst oder korrigierst. Der Kern ist reines Rust ohne Abhängigkeiten vom Betriebssystem und wird in der CI auf macOS und Windows mit Unit-Tests geprüft. Die macOS-App spricht über UniFFI mit ihm, die Windows-Tray-App ruft ihn direkt auf.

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

## Aus dem Quellcode bauen

Du brauchst Rust (stable, über rustup). Die macOS-App benötigt außerdem Xcode 26 oder neuer und [XcodeGen](https://github.com/yonaskolb/XcodeGen).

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

Das Xcode-Projekt wird aus `app/project.yml` erzeugt und nicht eingecheckt. Lokale Builds werden ad hoc signiert, deshalb fragt macOS nach jedem Neubauen erneut nach Berechtigungen. Um das zu vermeiden, trage deine eigene Signierungsidentität in die von Git ignorierte Datei `app/Config/Local.xcconfig` ein (siehe `app/Config/Signing.xcconfig`). Interne Namen behalten absichtlich die alte Schreibweise `TABswitcher`; Veröffentlichungen sind in [docs/RELEASING.md](docs/RELEASING.md) beschrieben.

Die Eingabeschicht unter macOS ohne die App ausprobieren (Terminal vorher Bedienungshilfen und Eingabeüberwachung erlauben):

```sh
cargo run -p tabswitcher-mac --example tap -- /tmp/ts
```

## Mitwirken

Issues und Pull Requests sind willkommen. Führe vor einem PR `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` und `cargo test --workspace` aus. Änderungen am Detektor müssen die Eval-Schwellen einhalten und den Bericht ausgeben:

```sh
cargo test --release -p tabswitcher-core --test eval -- --nocapture
cargo test --release -p tabswitcher-core --test eval_engine -- --nocapture
```

Gute Einstiegsbeiträge:

- Trage falsch korrigierte oder übersehene Wörter in `crates/core/tests/data/eval.tsv` ein (Format: `lang`, `typed`, `switch` oder `keep`, Quelle).
- Probiere die Windows-Beta in deinen Apps aus und melde, wo das Layout nicht umschaltet oder Tasten in falscher Reihenfolge ankommen.
- Führe die Messung mit echtem Tap aus [docs/perf.md](docs/perf.md) auf deinem Mac aus und melde die Werte.
- Erweitere die Standard-Ausnahmelisten in `assets/defaults/`.
- Verbessere eine Übersetzung dieses README.

## Lizenz

Code: [MIT](LICENSE).

Die Sprachmodelle in `assets/models/` stehen unter [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/) und basieren auf:

- [FrequencyWords](https://github.com/hermitdave/FrequencyWords) von Hermit Dave, erstellt aus OpenSubtitles-Daten (CC BY-SA 4.0);
- Dumps der belarussischen und kasachischen [Wikipedia](https://dumps.wikimedia.org/) (CC BY-SA 4.0).

Die Bewertungssätze stammen von [Tatoeba](https://tatoeba.org) (CC BY 2.0 FR) und sind nicht in der App enthalten. Details: [assets/models/ATTRIBUTION.md](assets/models/ATTRIBUTION.md) und [crates/core/tests/data/ATTRIBUTION.md](crates/core/tests/data/ATTRIBUTION.md).

Punto Switcher und Caramba Switcher sind Marken ihrer jeweiligen Inhaber. Tab Switcher steht in keiner Verbindung zu ihnen.

Dank an [Sparkle](https://sparkle-project.org), [UniFFI](https://github.com/mozilla/uniffi-rs), [fst](https://github.com/BurntSushi/fst), [Tauri](https://tauri.app) und [XcodeGen](https://github.com/yonaskolb/XcodeGen).
