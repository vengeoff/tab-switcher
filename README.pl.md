<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/readme/wordmark-dark.svg">
  <img src="assets/readme/wordmark-light.svg" width="420" height="72" alt="Tab Switcher">
</picture>

<h3>Wpisano <code>ghbdtn</code>, a chodziło o <code>привет</code>? Tab Switcher poprawia słowo podczas pisania.</h3>

Darmowa alternatywa dla Punto Switcher, o otwartym kodzie. Przepisuje słowa wpisane w złym układzie klawiatury i przełącza układ za Ciebie.<br>
Siedem języków, nauka na urządzeniu, bez telemetrii. Rdzeń w Ruście, natywna aplikacja SwiftUI dla macOS, Windows w becie.

[![Latest release](https://img.shields.io/github/v/release/vengeoff/tab-switcher?sort=semver&color=0b57c9)](https://github.com/vengeoff/tab-switcher/releases/latest)
[![CI](https://github.com/vengeoff/tab-switcher/actions/workflows/ci.yml/badge.svg)](https://github.com/vengeoff/tab-switcher/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/github/license/vengeoff/tab-switcher?color=15171a)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-macOS%2014%2B%20%7C%20Windows%20beta-15171a)](#install)
[![Languages](https://img.shields.io/badge/languages-7-15171a)](#languages)

[English](README.md) · [Русский](README.ru.md) · [Українська](README.uk.md) · [Deutsch](README.de.md) · **Polski**

[**Pobierz dla macOS**](https://github.com/vengeoff/tab-switcher/releases/latest) · [Windows (beta)](#windows-beta) · [Strona www](https://vengeoff.github.io/tab-switcher/)

<sub>Projekt studia <a href="https://tabdev.ru">TabDev</a></sub>

</div>

## Zobacz, jak to działa

<p align="center">
  <img src="assets/readme/demo.svg" width="760" alt="Słowo ghbdtn wpisane w układzie angielskim. Po spacji zostaje przepisane jako привет, a wskaźnik układu zmienia się z EN na RU.">
</p>

Piszesz w złym układzie i naciskasz spację. Tab Switcher usuwa `ghbdtn`, wpisuje `привет` i przełącza układ na rosyjski, więc następne słowo będzie poprawne. Podwójny Shift cofa poprawkę. Gdy w systemie włączone jest ograniczenie ruchu, obrazek powyżej pozostaje nieruchomy.

## Co nowego w 0.2.0

- **Pięć nowych języków.** Ukraiński, białoruski, kazachski, niemiecki i polski dołączają do rosyjskiego i angielskiego. Zobacz, [które pary przełączają się same](#languages).
- **Mądrzejsze poprawki.** Tolerancja literówek, podpowiedź języka z poprzedniego słowa, późniejsze poprawki krótkich słów (`z ghbdtn` → `я привет`), a adresy URL, ścieżki, e-maile i identyfikatory pozostają nietknięte.
- **Nauka, która się dostosowuje.** Progi dla każdej pary języków dopasowywane do Twoich cofnięć i ręcznych poprawek, profile dla aplikacji, „Naucz się z mojego tekstu” i opcjonalna podpowiedź, gdy nie jest pewna.
- **Windows (beta).** Ten sam rdzeń w Ruście z hookiem klawiatury i aplikacją w zasobniku.

## Funkcje

| | Co robi |
|---|---|
| Poprawki w locie | Przepisuje słowo po spacji, znaku interpunkcyjnym lub Enter i przełącza układ. Może też poprawiać w środku słowa, gdy układ jest wyraźnie zły. |
| Nie rusza wątpliwych przypadków | Gdy ma wątpliwości, zostawia słowo tak, jak wpisano: błędna poprawka kosztuje więcej niż pominięta. |
| Kod i linki pozostają nienaruszone | `https://…`, `~/projects`, `user@mail.com`, `getValue`, `OAuth2` nigdy nie są zamieniane. |
| Tolerancja literówek | Słowo oddalone o jedną pomyłkę klawiszową od popularnego nadal zostanie poprawione, a literówka wpisana w poprawnym układzie nie zamieni się w bzdury. |
| Krótkie słowa | `z ghbdtn` → `я привет`: krótkie słowo poprawia się razem z następnym, gdy tylko ten wyraźnie wskazuje język. |
| Kontekst | Język poprzedniego słowa przechyla szalę przy następnym. |
| Skróty klawiszowe | Podwójny Shift poprawia lub cofa ostatnie słowo. Osobne skróty poprawiają zaznaczenie, transliterują je, zmieniają wielkość liter lub wstrzymują działanie. |
| Profile dla aplikacji | Automatycznie, tylko skrótem lub wyłączone, osobno dla każdej aplikacji. Terminale i edytory kodu startują w trybie ścisłym: bez przełączania w środku słowa i z wyższym progiem. |
| Nauka | Dwa cofnięcia poprawki i przestaje poprawiać to słowo. Dwie ręczne poprawki i zaczyna je poprawiać. Nazwy i żargon, który wciąż wpisujesz, stają się znanymi słowami. |
| Adaptacyjne progi | Każda para języków staje się odważniejsza lub ostrożniejsza, zależnie od tego, jak często cofasz jej poprawki lub ręcznie poprawiasz słowa. |
| Nauka z mojego tekstu | Wybierz plik `.txt`: słowa, których brakuje w słowniku i które pojawiają się co najmniej dwa razy, trafiają do Twojego słownictwa. Sam tekst nie jest zachowywany. |
| Podpowiedź przy niskiej pewności | Opcjonalna, domyślnie wyłączona. Gdy słowo prawie kwalifikowało się do poprawy, ikona w pasku menu przez 1,5 s pokazuje drugi język; podwójny Shift je konwertuje. |
| Autozamiana i wyjątki | `спс` → `спасибо`. Słowa, których nigdy nie rusza (`ssh`, `npm`, `kubectl`). Wstrzymuje działanie w polach haseł. |
| Zwykłe pliki | Wyjątki, autozamiany i nauczone słowa importują się i eksportują jako TXT i CSV, z raportem błędów dla każdego wiersza. |

<a id="languages"></a>

## Języki

Rosyjski, angielski, ukraiński, białoruski, kazachski, niemiecki i polski. Jednocześnie aktywnych może być do czterech, po jednym układzie na język. Warianty układów, np. ABC, US, Russian i Russian PC, są odczytywane z układów zainstalowanych na komputerze. Domyślnie włączone są zainstalowane języki, które przełączają się między sobą automatycznie, zaczynając od angielskiego, zwykle angielski i rosyjski; języki obsługiwane tylko skrótem włącza się ręcznie w ustawieniach.

Pary z różnymi pismami (cyrylica i łacinka) dają w złym układzie wyraźne bzdury, dlatego mogą przełączać się automatycznie. Gdy dwa języki mają to samo pismo lub większość wspólnych słów, pomyłkę trudno odróżnić od prawdziwego słowa: takie pary działają tylko skrótem (podwójny Shift) i nigdy nie przełączają się same. Tryb każdej pary wynika z jej własnego przebiegu ewaluacji, a para, która nie spełnia progu jakości, trafia z samym skrótem.

| Para | Tryb |
|---|---|
| Angielski ↔ rosyjski | Automatycznie |
| Angielski ↔ ukraiński | Automatycznie |
| Angielski ↔ białoruski | Automatycznie |
| Angielski ↔ kazachski | Tylko skrótem |
| Angielski ↔ niemiecki | Tylko skrótem |
| Angielski ↔ polski | Tylko skrótem |
| Rosyjski ↔ ukraiński | Tylko skrótem |
| Rosyjski ↔ niemiecki | Automatycznie |
| Rosyjski ↔ polski | Automatycznie |
| Każda inna para | Tylko skrótem |

## Dokładność i szybkość

Zmierzono na zbiorach ewaluacyjnych z tego repozytorium, rosyjski i angielski, kompilacja release na Apple M1 Pro. Metoda i surowe tabele: [docs/eval.md](docs/eval.md) oraz [docs/perf.md](docs/perf.md).

| Miara | Wynik |
|---|---|
| Ocena na poziomie słów, 3 201 słów | precyzja 100%, czułość 98,0% |
| 26 009 słów z prawdziwych zdań, wpisanych w poprawnym układzie | 0 słów zmienionych |
| Te same zdania wpisane w złym układzie | poprawiono 94,3%, zepsuto 0 słów |
| To samo, z literówkami w 3% słów | precyzja 99,5%, czułość 96,8% |
| 624 adresy URL, e-maile, ścieżki i fragmenty kodu | 0 zepsutych |
| Obsługa klawiszy w rdzeniu (benchmark w procesie) | p99 około 4,4 µs |
| Wykrywanie granicy słowa, łącznie z szukaniem literówek | p99 9 do 13 µs |
| Pamięć, aplikacja macOS z działającym rdzeniem | około 28 MB (szacunek) |
| Obciążenie CPU w spoczynku | 0,0% |

Precyzja i czułość (recall) dla każdej pary, przy dwóch i przy trzech aktywnych językach: [docs/eval.md](docs/eval.md#per-pair). Windows jeszcze nie został zmierzony.

## Porównanie z Punto Switcher i Caramba Switcher

| | Tab Switcher | Punto Switcher | Caramba Switcher |
|---|---|---|---|
| Platformy | macOS 14+ (Apple Silicon), Windows (beta) | Windows, macOS | Windows, macOS |
| Cena | Bezpłatny | Bezpłatny | Classic (Windows) jest bezpłatny; Pro kosztuje 499 ₽ rocznie po 3-dniowym okresie próbnym |
| Kod źródłowy | Otwarty, MIT | Zamknięty | Nieopublikowany |
| Języki wymienione na oficjalnej stronie | 7 | Rosyjski, angielski | Rosyjski, angielski (Pro) |
| Uczy się z Twoich poprawek | Tak, na urządzeniu; listę widać, można ją wyeksportować i usunąć | Nie (wersja na Mac) | Tak |
| Import i eksport słowników | TXT i CSV | Nie (wersja na Mac) | Nie wspomniano na oficjalnej stronie |
| Sieć | Brak w rdzeniu; tylko sprawdzanie aktualizacji | Zamknięte źródło, nie da się zweryfikować | Pro aktualizuje model językowy co tydzień; edycja Corporate działa offline |

Na podstawie oficjalnych stron [Punto Switcher](https://yandex.ru/soft/punto/) i [Caramba Switcher](https://caramba-switcher.com/), sprawdzonych w grudniu 2026 roku. Jeśli coś jest nieaktualne, [otwórz zgłoszenie](https://github.com/vengeoff/tab-switcher/issues).

<a id="install"></a>

## Instalacja

### macOS

Wymaga macOS 14 (Sonoma) lub nowszego na Apple Silicon (M1 lub nowszym). Komputery Mac z procesorami Intel nie są obsługiwane.

1. **Pobierz** `TabSwitcher-<version>.dmg` z [Releases](https://github.com/vengeoff/tab-switcher/releases/latest), otwórz go i przeciągnij Tab Switcher do folderu Programy.
2. **Otwórz przy pierwszym uruchomieniu.** Ta wersja nie jest notaryzowana, więc podwójne kliknięcie jest blokowane. Kliknij prawym przyciskiem Tab Switcher.app w Programach, wybierz Otwórz, a potem ponownie Otwórz. W macOS 15 i nowszych, jeśli nie ma przycisku Otwórz, przejdź do Ustawienia systemowe → Prywatność i ochrona i kliknij Otwórz mimo to. Jest to potrzebne raz na wersję.
3. **Przyznaj dwa uprawnienia** w Ustawienia systemowe → Prywatność i ochrona. Okno uprawnień aplikacji otwiera odpowiednie sekcje i zamyka się samo, gdy oba są włączone.
   - **Monitorowanie wprowadzania**, aby widzieć naciśnięcia klawiszy i wykrywać słowo w złym układzie. Naciśnięcia nie są zapisywane ani nigdzie wysyłane.
   - **Dostępność**, aby usuwać słowo, wpisywać poprawione i odczytywać zaznaczenie dla skrótów zaznaczenia.
4. **Sprawdź układy.** Włącz układy dla swoich języków w Ustawienia systemowe → Klawiatura → Źródła wprowadzania: Tab Switcher działa z układami włączonymi tam. Wpisz `ghbdtn` i spację.

Ponieważ wersja nie jest podpisana identyfikatorem Developer ID, macOS może po aktualizacji ponownie zapytać o oba uprawnienia.

Homebrew: szablon cask znajduje się w [packaging/homebrew](packaging/homebrew/tab-switcher.rb); tap nie został jeszcze opublikowany.

<a id="windows-beta"></a>

### Windows (beta)

Wymaga Windows 10 22H2 lub Windows 11, x64 lub ARM64.

1. **Pobierz** `TabSwitcher-<version>-x64-setup.exe` (na ARM64 `-arm64-setup.exe`) z [Releases](https://github.com/vengeoff/tab-switcher/releases/latest). Instalacja działa dla bieżącego użytkownika i nie wymaga praw administratora.
2. **Przejdź przez SmartScreen.** Instalator nie jest jeszcze podpisany, więc Windows pokazuje „System Windows chronił twój komputer” (Windows protected your PC). Kliknij Więcej informacji, a potem Uruchom mimo to. Niektóre programy antywirusowe oznaczają każdą aplikację, która łączy hook klawiatury z wpisywanym tekstem. Pełny kod źródłowy jest tu, żeby go sprawdzić.
3. **Znajdź ikonę w zasobniku.** Stamtąd otwierasz ustawienia. Dane znajdują się w `%APPDATA%\TabSwitcher\`.

Czego brakuje w becie: skróty do zaznaczenia (poprawianie zaznaczenia, transliteracja, zmiana wielkości liter) na razie nie działają, a pamięć i opóźnienia na Windows nie zostały zmierzone. Uwagi o warstwie wprowadzania: [docs/windows.md](docs/windows.md). Zgłoszenia błędów z nazwą aplikacji i Twoimi układami bardzo pomagają.

## Skróty klawiszowe

| Działanie | macOS | Windows (beta) |
|---|---|---|
| Popraw ostatnie słowo lub cofnij poprawkę | <kbd>⇧</kbd> <kbd>⇧</kbd> | <kbd>Shift</kbd> <kbd>Shift</kbd> |
| Popraw zaznaczony tekst | <kbd>⌥</kbd><kbd>⇧</kbd><kbd>Space</kbd> | jeszcze nie |
| Transliteruj zaznaczenie | <kbd>⌃</kbd><kbd>⌥</kbd><kbd>T</kbd> | jeszcze nie |
| Zmień wielkość liter w zaznaczeniu | <kbd>⌃</kbd><kbd>⌥</kbd><kbd>C</kbd> | jeszcze nie |
| Wstrzymaj i wznów | <kbd>⌃</kbd><kbd>⌥</kbd><kbd>P</kbd> | <kbd>Shift</kbd><kbd>Scroll Lock</kbd> |

Wszystkie skróty można zmienić w Ustawieniach.

## Import i eksport

Twoje listy to zwykłe pliki UTF-8, w `~/Library/Application Support/TABswitcher/` na macOS i `%APPDATA%\TabSwitcher\` na Windows. Akceptowane są zakończenia wierszy z Windows i BOM. Import scala lub zastępuje dane i podaje, ile wierszy dodano, ile było duplikatów i w których wierszach wystąpiły błędy.

| Plik | Format | Przykład |
|---|---|---|
| `exceptions.txt` | jedno słowo w wierszu, `#` zaczyna komentarz | `ssh` |
| `autoreplace.csv` | CSV z nagłówkiem `from,to` | `спс,спасибо` |
| `learned.csv` | CSV z nagłówkiem `word,lang,count`, `lang` to kod języka, np. `ru`, `en`, `uk` | `kubectl,en,4` |
| `stats.csv` | liczniki dla każdej pary języków do adaptacyjnych progów, nagłówek `from,to,switches,undos,manual,shift`, bez słów | `en,ru,120,1,3,0` |

## Prywatność

- Naciśnięcia klawiszy nigdy nie są rejestrowane, zapisywane ani nigdzie wysyłane.
- W pamięci przechowuje bieżące i poprzednie słowo, krótką listę ostatnich poprawek dla menu oraz, gdy nauka jest włączona, liczniki nieznanych słów.
- Na dysku zapisuje tylko Twoje listy, nauczone słowa i liczniki dla par. „Naucz się z mojego tekstu” zachowuje dodane słowa i odrzuca tekst.
- Wykluczone aplikacje i pola haseł nie są przetwarzane. W Windows pomijane są też okna z podwyższonymi uprawnieniami (administratora).
- Rdzeń nie wysyła żadnych żądań sieciowych. Jedynym wyjątkiem jest sprawdzanie aktualizacji w wydaniach z wbudowanym aktualizatorem. Na macOS można je wyłączyć; beta dla Windows, jeśli zbudowano ją z aktualizatorem, ma w ustawieniach w zasobniku przełącznik „Sprawdzaj aktualizacje”, domyślnie włączony; gdy jest wyłączony, nic nie idzie do sieci. Znaleziona aktualizacja jest instalowana dopiero po kliknięciu „Aktualizuj”. Wersje budowane ze źródeł nie mają aktualizatora wcale.

Hasło złożone wyłącznie z liter, wpisane w polu nieoznaczonym jako pole hasła, może trafić do `learned.csv` jak każde inne powtarzające się nieznane słowo. Możesz przeglądać, eksportować lub usuwać listę albo wyłączyć naukę. Pełny tekst: [polityka prywatności](https://vengeoff.github.io/tab-switcher/privacy.html) (po rosyjsku).

## Jak to działa

```mermaid
flowchart LR
    key([Key press]) --> hook["Event tap on macOS<br/>keyboard hook on Windows"]
    hook --> core["Rust core<br/>detector, context, learning"]
    core -->|wrong layout| fix["Erase, retype,<br/>switch layout"]
    core -->|right or unsure| keep([Leave as typed])
    files[("TXT and CSV files<br/>on your device")] <--> core
```

Dla każdego słowa rdzeń porównuje, jak wygląda ono w wpisanej postaci i w każdym innym aktywnym układzie, korzystając z częstotliwości słów i trigramów znaków. Przełącza tylko wtedy, gdy jedna interpretacja wyraźnie wygrywa, i uczy się z tego, co cofasz i poprawiasz. Rdzeń to czysty Rust bez zależności od systemu, testowany jednostkowo w CI na macOS i Windows. Aplikacja macOS komunikuje się z nim przez UniFFI, a aplikacja w zasobniku Windows wywołuje go bezpośrednio.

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

## Budowanie ze źródeł

Potrzebny jest Rust (stable, przez rustup). Aplikacja macOS wymaga też Xcode 26 lub nowszego oraz [XcodeGen](https://github.com/yonaskolb/XcodeGen).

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

Projekt Xcode jest generowany z `app/project.yml` i nie trafia do repozytorium. Lokalne kompilacje są podpisywane ad hoc, więc macOS po każdym przebudowaniu ponownie pyta o uprawnienia. Aby tego uniknąć, wpisz własną tożsamość podpisu w ignorowanym przez git pliku `app/Config/Local.xcconfig` (zob. `app/Config/Signing.xcconfig`). Nazwy wewnętrzne celowo zachowują starą pisownię `TABswitcher`; o wydaniach piszemy w [docs/RELEASING.md](docs/RELEASING.md).

Wypróbuj warstwę wprowadzania na macOS bez aplikacji (najpierw przyznaj terminalowi Dostępność i Monitorowanie wprowadzania):

```sh
cargo run -p tabswitcher-mac --example tap -- /tmp/ts
```

## Współpraca

Zgłoszenia (issues) i pull requesty są mile widziane. Przed PR uruchom `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` i `cargo test --workspace`. Zmiany w detektorze muszą zachować progi ewaluacji i wypisywać raport:

```sh
cargo test --release -p tabswitcher-core --test eval -- --nocapture
cargo test --release -p tabswitcher-core --test eval_engine -- --nocapture
```

Dobre pierwsze wkłady:

- Dodaj błędnie poprawione lub pominięte słowa do `crates/core/tests/data/eval.tsv` (format: `lang`, `typed`, `switch` lub `keep`, źródło).
- Wypróbuj betę Windows w swoich aplikacjach i zgłoś, gdzie układ się nie przełącza lub klawisze docierają w złej kolejności.
- Uruchom pomiar na prawdziwym tapie z [docs/perf.md](docs/perf.md) na swoim Macu i zgłoś wyniki.
- Rozszerz domyślne listy wyjątków w `assets/defaults/`.
- Popraw tłumaczenie tego README.

## Licencja

Kod: [MIT](LICENSE).

Modele językowe w `assets/models/` są objęte licencją [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/) i pochodzą z:

- [FrequencyWords](https://github.com/hermitdave/FrequencyWords) autorstwa Hermit Dave, opartego na danych OpenSubtitles (CC BY-SA 4.0);
- zrzutów białoruskiej i kazachskiej [Wikipedii](https://dumps.wikimedia.org/) (CC BY-SA 4.0).

Zdania do ewaluacji pochodzą z [Tatoeba](https://tatoeba.org) (CC BY 2.0 FR) i nie są dołączone do aplikacji. Szczegóły: [assets/models/ATTRIBUTION.md](assets/models/ATTRIBUTION.md) oraz [crates/core/tests/data/ATTRIBUTION.md](crates/core/tests/data/ATTRIBUTION.md).

Punto Switcher i Caramba Switcher są znakami towarowymi swoich właścicieli. Tab Switcher nie jest z nimi powiązany.

Dziękujemy: [Sparkle](https://sparkle-project.org), [UniFFI](https://github.com/mozilla/uniffi-rs), [fst](https://github.com/BurntSushi/fst), [Tauri](https://tauri.app) i [XcodeGen](https://github.com/yonaskolb/XcodeGen).
