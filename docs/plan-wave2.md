# Tab Switcher — план волны 2

Волна 1 (`docs/plan.md`, задачи 1–13) закрыта: macOS, RU ↔ EN, ядро на Rust, SwiftUI-оболочка, обучение, импорт и экспорт, релизный пайплайн, лендинг. Этот файл описывает волну 2: три трека (Windows, больше языков, качество коррекции) и долги macOS, которые нужно закрыть первыми. Нумерация задач продолжает волну 1 (Task 14+), чтобы записи в `.superpowers/sdd/progress.md` не пересекались.

## Контекст

Что есть в коде и на что опирается план:

- `crates/core` не зависит от ОС. Язык задан как `enum Lang { En, Ru }` с `Lang::other()`. На двух языках завязаны `KeyMap { en, ru }`, `Detector { en, ru }`, `Word { typed, other }` в движке, `UserData.learned: [HashMap; 2]`, `app_prior.csv` с колонками `app,en,ru`, а также `is_letter` и `storable`, продублированные в `detect.rs`, `learn.rs` и `tools/build-models`.
- Коды клавиш в ядре — виртуальные коды macOS (`kVK_*`): `BACKSPACE = 51`, `RESET_KEYS`, пробельные `49/48/36/76`. Те же коды записаны в строках хоткеев в `settings.toml` (`"opt+shift+49"`). Это позиционные коды, поэтому их можно переиспользовать на Windows через таблицу scancode → kVK, и ядро при этом не меняется.
- `Detector::decide` сравнивает пару «как набрано» и «в другой раскладке». Константы (`MARGIN`, `FREQ_RATIO`, `TOP_*`) подобраны на `tests/data/eval.tsv`. Оценка (eval) пословная, без контекста. Пороги `top_*` вычисляются при старте полным сканированием словаря.
- Модели: `assets/models/{en,ru}.{dict,tri}.fst`, всего 3,2 МБ, встроены через `include_bytes!`. Источник — FrequencyWords 2018 (CC BY-SA 4.0). В 2018-й выгрузке есть `uk`, `kk`, `de`, `fr`, `es`, `pl`, а **`be` нет**.
- `crates/mac/src/service.rs` и `ffi.rs` содержат много логики без привязки к платформе: веер настроек, сохранение с debounce, CRUD, импорт и экспорт. `inject::plan` тоже не зависит от платформы. Всё это нужно и Windows.
- Производительность (`docs/perf.md`): логика колбэка p99 ≈ 5 мкс, footprint приложения ≈ 28 МБ при цели ≤ 30 МБ. p99 реального тапа ещё не измерен.
- Открытые хвосты (`progress.md`): живая проверка быстрого набора, первый прогон `release.yml` по тегу, решение по Developer ID, пересъёмка скриншота хоткеев, `key_delay_us` спит внутри колбэка.

## Global Constraints (волна 2)

Перенесено из волны 1 и уточнено:

- Платформы: macOS `aarch64-apple-darwin` ≥ 14 (как было). Windows 10 22H2+ и 11, `x86_64-pc-windows-msvc` и `aarch64-pc-windows-msvc`.
- Память в простое (окно настроек закрыто, ядро работает, до 4 активных языков). macOS: phys_footprint ≤ 30 МБ. Windows: private working set ≤ 25 МБ (колонка «Память» в Диспетчере задач). CPU в простое ≈ 0%.
- Колбэк перехвата (CGEventTap / `WH_KEYBOARD_LL`): p99 ≤ 1 мс. `Detector::decide` (все кандидаты, включая допуск опечаток): p99 ≤ 100 мкс на прогоне eval. Тап переподключается при `TapDisabledBy*`. Хук Windows проверяется сторожем (Windows молча снимает хук, превысивший `LowLevelHooksTimeout`).
- Качество. Пословный eval для каждой пары с автопереключением: precision ≥ 99,5%, recall ≥ 95% (слова длиной ≥ 3). Фразовый eval (Task 18): precision ≥ 99,5%, recall не ниже записанного базового значения минус 0,5 п.п., `broken = 0` на срезе `tokens`. Пара, которая не проходит планку, поставляется в режиме «только по хоткею».
- `crates/core` не зависит от ОС; собирается и тестируется в CI на macOS и Windows.
- Сеть: ни одной сетевой операции в `crates/core`, `crates/mac`, `crates/win`. Исключение одно — компонент обновлений: Sparkle (Swift) на macOS и `tauri-plugin-updater` в оболочке Windows за cargo-фичей `updater`. Сборки из исходников идут без этой фичи.
- Нажатия никогда не логируются. Новые персистентные данные: `stats.csv` (только счётчики по парам языков, без слов). «Обучение на тексте» сохраняет только слова, прошедшие фильтр приватности; сам текст не хранится.
- Пользовательские файлы: macOS — `~/Library/Application Support/TABswitcher/`. Путь не меняется при переименовании в Tab Switcher: данные пользователей не переносим. Windows — `%APPDATA%\TabSwitcher\`. Запись атомарная (temp + rename).
- Совместимость форматов: файлы v1 читаются всегда. `settings.toml` получает `version = 2`. Откат на старую версию не должен ронять приложение, и `excluded_apps`, `learned.csv`, `exceptions.txt`, `autoreplace.csv` при откате не теряются.
- Conventional commits; каждый коммит заканчивается строкой `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Коммиты только в рамках задач.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` и `cargo test` зелёные в обоих CI-джобах после каждой задачи.
- Минимум кода: никаких абстракций, опций и зависимостей, которые задаче не нужны.

## Новые общие типы (вводятся в Task 19)

```rust
// crates/core/src/layout.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang { En, Ru /* + Uk, Be, Kk, De, Fr, Es, Pl in Tasks 34–36 */ }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script { Latin, Cyrillic }
impl Lang {
    pub const ALL: &'static [Lang];
    pub fn code(self) -> &'static str;             // "en", ISO 639-1
    pub fn from_code(s: &str) -> Option<Lang>;
    pub fn script(self) -> Script;
    pub fn is_letter(self, c: char) -> bool;       // lowercase letters of the alphabet; single source of truth
}
// Lang::other() is removed.

// crates/core/src/detect.rs
/// None = keep; Some(l) = switch to layout `l`.
pub fn decide(&self, typed: &str, typed_lang: Lang, cands: &[(Lang, &str)], ev: &dyn Evidence, app: &str, ctx: Ctx) -> Option<Lang>;
pub fn decide_prefix(&self, typed: &str, typed_lang: Lang, cands: &[(Lang, &str)], ev: &dyn Evidence, ctx: Ctx) -> Option<Lang>;
#[derive(Clone, Copy, Default)] pub struct Ctx { pub prev: Option<Lang> /* Task 23 */, pub strict: bool /* Task 27 */ }
```

Правило активного набора: на каждый язык одна раскладка. Набор совпадает с языками в `KeyMap` (`KeyMap::langs()`). Варианты раскладок (Dvorak, Colemak, RU фонетическая) — это разные таблицы `KeyMap` для одного `Lang`, а не новые языки. Если у пользователя включены две раскладки одного языка, в настройках он выбирает одну рабочую. Пока активна вторая, движок неактивен (сейчас так же ведёт себя раскладка «не EN и не RU»).

## Порядок и вехи

| Веха | Задачи | Результат | Усилие |
|---|---|---|---|
| M0: первый публичный релиз macOS | 14–17 | `v0.1.0` выпущен, p99 реального тапа измерен, решение по подписи принято | 4 × S |
| M1 «2.0»: коррекция (macOS, RU/EN) | 18–30 | фразовый eval, обобщённые типы, `core::session`, settings v2, улучшения детектора с измеренным приростом | 3 × S, 8 × M, 1 × L |
| M2 «2.0»: языки (macOS) | 31–37 | UK, BE, KK, DE, FR, ES, PL и варианты раскладок; тег `v0.2.0` | 1 × S, 6 × M |
| M3 «2.1»: Windows beta | 38–45 | `crates/win`, оболочка Tauri, установщик, подпись, обновления; тег `v0.3.0-beta.1` | 2 × S, 4 × M, 2 × L |

Зависимости: 18 → 19 → (20, 21) → треки. Треки 3 и 2 идут последовательно (оба меняют `detect.rs` и `engine.rs`). Задачи Windows 38–39 можно начинать параллельно сразу после Task 20, а 40+ — после Task 21. S — до дня работы агента, M — 1–3 дня, L — больше.

Для Windows нужна живая машина. Минимальный вариант — Windows 11 ARM в UTM или Parallels на этом Mac плюс прогоны x64 в CI. Ручные проверки x64 (Task 45) нужно провести хотя бы раз на реальном x64-железе.

---

## Блок A. Долги macOS (M0)

### Task 14: Живая проверка быстрого набора и p99 реального тапа (S)

Files: `docs/perf.md` (строка «Callback p99 with the real tap»), `crates/mac/src/tap.rs` (только при найденных нарушениях).

- Человек печатает 60 с в режиме `TAP_SECS=60 cargo run --release -p tabswitcher-mac --features perf --example tap` со скоростью не ниже 8 символов/с, по смешанному RU/EN-тексту в неправильной раскладке, в TextEdit, Safari, Telegram, VS Code, Terminal. Записать p50/p99/max и приложения.
- Тот же сценарий в собранном `.app`: проверить на глаз, что при быстром наборе нет перестановки символов, потерянных backspace и двойных замен. Найденные дефекты оформить как fix в этой же задаче.
- Хвост из `progress.md`: `key_delay_us` спит внутри колбэка. Правило: если `key_delay_us × число шагов > 20 мс`, действие выполняется на рабочем потоке через HID-уровень, а не через proxy. Тест на планировщик: пороговое значение выбирает путь.
- Acceptance: в `docs/perf.md` нет «to be filled», p99 ≤ 1 мс или открыт issue с цифрами.
- Commit `perf(mac): measure real tap latency under fast typing`.

### Task 15: Решение по Developer ID (S, решение владельца)

- Варианты описаны в разделе «Решения за владельцем». Рекомендация: купить Developer ID ($99/год) до включения Sparkle. Без него каждое обновление меняет cdhash, и macOS сбрасывает Input Monitoring и Accessibility.
- Если «да»: завести 5 секретов из `docs/RELEASING.md`, перезапустить релиз, `spctl -a -vv` на DMG показывает «Notarized Developer ID».
- Если «нет»: `SPARKLE_*` не заводить (обновлятор не компилируется). В README и на сайте написать, что обновление делается переустановкой и права нужно выдать заново.
- Commit `docs: record signing decision` (только `docs/RELEASING.md`).

### Task 16: Первый прогон релиза по тегу (S)

- Дождаться переименования (параллельная работа), затем `git tag v0.1.0 && git push origin v0.1.0`.
- Проверить открытые пункты из `progress.md`: метку раннера `macos-26`, закреплённые SHA действий, sha256 тарбола Sparkle, Xcode ≥ 26 на раннере, `minos 14.0` у бинаря (`vtool -show-build`), DMG ставится и запускается на чистой macOS 14 (VM), Pages отдаёт `appcast.xml` и сайт, cask из summary проходит `brew audit --cask --new`.
- Найденное чинить коммитами `ci:` в этой задаче. Тег на исправленный коммит перевыпускается как `v0.1.1`; существующий тег не переписывать.
- Acceptance: в GitHub Release лежит DMG и `.sha256`, установка проходит онбординг прав.

### Task 17: Скриншот хоткеев и мелкие хвосты UI (S)

Files: `site/assets/*`, `app/TABswitcher/Settings/*.swift`.

- Переснять скриншот вкладки «Хоткеи» (на нём старая подпись «Импорт и экспорт»), пережать в webp.
- Хвосты Task 10: подсказку хоткея сбрасывать по Esc; `onAppear` меню заменить на обновление по событию слушателя.
- Commit `fix(app): hotkey hint reset, refresh screenshots`.

---

## Блок B. Фундамент (M1)

### Task 18: Фразовый eval движка (M)

Files: `crates/core/tests/eval_engine.rs`, `crates/core/tests/data/sentences-{en,ru}.txt`, `crates/core/tests/data/mixed.txt`, `crates/core/tests/data/tokens.txt`, `crates/core/tests/data/ATTRIBUTION.md`, `tools/build-models/fetch-tatoeba.sh`, подкоманда `build-models gen-sentences`, `docs/eval.md`.

Зачем: пословный `eval.tsv` не видит контекст, короткие слова, URL и опечатки, и он не прогоняет движок целиком (раннее переключение, повтор нажатия, отмену). Все улучшения трека 3 измеряются этим харнессом. `eval.tsv` остаётся как есть и служит метрикой детектора.

- Данные: предложения Tatoeba (CC BY 2.0 FR, атрибуция в `ATTRIBUTION.md`) из пословных выгрузок `rus_sentences.tsv.bz2` и `eng_sentences.tsv.bz2`. `gen-sentences` выбирает детерминированно (существующий `next()` из `gen_eval.rs`) по 2 000 предложений длиной 3–15 слов на язык. `mixed.txt`: около 150 рукописных строк с пометкой языка у каждого слова, например `открой/ru PR/en в/ru GitLab/en`. `tokens.txt`: около 300 строк кода, URL, e-mail, путей, `snake_case`, `camelCase`, версий, хешей; все они должны остаться как набраны.
- Симулятор (`struct Sim { screen: String, layout: Lang, engine: Engine }`): чтобы «набрать» слово `w` языка `L` в текущей раскладке `X`, для каждого символа берётся `KeyMap::key_for(L, ch)`, получается `KeyInput`, вызывается `Engine::on_key(k, X, app)`. `Action::None` добавляет на экран символ клавиши в раскладке `X`. `Replace` удаляет `delete` символов, вставляет `insert`, ставит `layout = switch_to` и при `repost` добавляет символ клавиши в новой раскладке. Между словами нажимается пробел, в конце предложения — пунктуация.
- Сценарии: `start_wrong` (предложение начато в неправильной раскладке, вручную не переключает), `start_right`, `mixed` (перед словом другого языка «пользователь» переключает раскладку с вероятностью 0,7), `typo` (3% слов с одной заменой на соседнюю клавишу или пропуском буквы; правильный результат — слово с опечаткой в правильной раскладке).
- Метрики на каждое задуманное слово: `wrong` (набиралось не в своей раскладке), `fixed` (wrong, и на экране в итоге задуманное слово), `missed`, `broken` (не wrong, а на экране не то). precision = fixed / (fixed + broken), recall = fixed / wrong, плюс `chars_late` (среднее число символов в неправильной раскладке до переключения) и p99 времени `on_key`. Таблица по сценариям и срезам: `len1-2`, `len≥3`, `tokens`, `typo`.
- В этой задаче тест не падает по планкам (`assert` только на `broken == 0` для `start_right` без `typo`). Он печатает таблицу; базовые цифры записываются в `docs/eval.md`. Начиная с Task 19 тест сравнивает результат с базой: precision ≥ 0,995, recall ≥ база − 0,005.
- Время прогона в `--release` ≤ 15 с.
- Commit `test(core): sentence-level engine eval harness`.

### Task 19: Обобщение `Lang` на N языков без изменения поведения (L)

Files: `crates/core/src/{layout,detect,engine,learn,io,store,text}.rs`, `crates/mac/src/{input_source,service,tap,ffi}.rs`, `app/TABswitcher/*.swift` (только места с `FfiLang`), `tools/build-models/src/{main,gen_eval}.rs`.

Интерфейсы — раздел «Новые общие типы» выше, плюс:

```rust
impl KeyMap {
    pub fn new(tables: &[(Lang, &[(u16, char, char)])]) -> KeyMap;
    pub fn langs(&self) -> &[Lang];                 // active set, in the given order
    // char_for / key_for / convert keep their signatures
}
impl Detector { pub fn embedded(langs: &[Lang]) -> Detector; pub fn best_reading(&self, cands: &[(Lang, &str)]) -> Option<Lang>; }
```

Rules:
- Поведение для EN/RU не меняется ни на символ: `eval.tsv` даёт тот же список ошибок и те же precision и recall, фразовый eval совпадает с базой Task 18. Это и есть приёмка.
- `is_letter` и проверки алфавита берутся только из `Lang::is_letter`; дубли в `detect.rs`, `learn.rs::storable` и `build-models` удаляются (`build-models` зависит от `tabswitcher-core`).
- `Detector::decide`: тело текущей функции становится `decide_pair(typed, a, other, b)`. Мультикандидатное правило: собрать кандидатов, для которых `decide_pair == Switch`. Если кандидат один — переключить на него. Если их несколько — выбрать тот, чей `score` выше следующего на `MULTI_MARGIN`, иначе взять `ctx.prev`, если он среди кандидатов, иначе Keep. Чтение, совпадающее с набранным (одинаковые клавиши в раскладках одной письменности), кандидатом не считается.
- Пороги `top_tiny`, `top_short` и `top_prefix` записываются в `*.dict.fst` при сборке служебными ключами `"\u{2}"`, `"\u{3}"`, `"\u{4}"`, как уже записан `"\u{1}"`. Сканирование словаря при старте удаляется. Модели EN/RU пересобираются; слова и частоты в них не меняются.
- `Engine`: `Word` хранит набранные клавиши `keys: Vec<(u16, bool, bool)>` и `typed`; чтения в других раскладках вычисляются в момент решения через `KeyMap` (не больше 24 × 3 поисков). `flip(to)` пересчитывает `typed` из `keys`. `on_convert_last` без активной отмены переводит в `best_reading`; повторное нажатие сразу после этого перебирает следующий язык по кругу.
- `UserData`: `learned` и `pending` становятся `Vec<HashMap<String, u32>>` с индексом `Lang as usize`; `app_prior` — `HashMap<String, Vec<u32>>`. `app_prior(app, l) = (c_l + 1) / (total + n_active)` — при n = 2 это та же формула.
- `io::read_learned` разбирает `lang` через `Lang::from_code`.
- FFI: язык передаётся строкой (`lang_code: String`, `"en"`), а не `FfiLang`. Тогда добавление языка не ломает исчерпывающие `switch` в Swift. Бейдж в меню — `code.uppercased()`.
- mac: `Sources` становится `Vec<(Lang, Source)>`. Язык источника — первый элемент `kTISPropertyInputSourceLanguages`, сопоставленный через `Lang::from_code`. `layout: AtomicU8` хранит `Lang as u8`, а `NO_LAYOUT = u8::MAX`.
- Tests: всё существующее зелёное, плюс мультикандидатный unit-тест на фикстуре из трёх таблиц (EN и две копии RU с разными символами на одной клавише): ничья даёт Keep, а с `ctx.prev` выбирается язык контекста.
- Acceptance: diff таблицы `eval` до и после пустой; бенч `cargo test --release -p tabswitcher-core bench -- --ignored` показывает p99 не хуже +10%.
- Commit `refactor(core): generalize languages beyond EN/RU`.

### Task 20: `core::session` и `core::inject` — общая логика для платформ (M)

Files: `crates/core/src/{session,inject}.rs`, `crates/core/src/store.rs`, `crates/mac/src/{service,ffi,inject}.rs`.

```rust
// crates/core/src/session.rs — everything in Service/Core that does not touch the OS
pub struct Session { /* settings, engine, user (Arc<Mutex<UserData>>), store, save_failed; lock order settings → engine → user */ }
impl Session {
    pub fn load(store_dir: PathBuf, keymap: KeyMap) -> std::io::Result<(Session, Vec<String> /*warnings*/)>;
    pub fn engine(&self) -> MutexGuard<'_, Engine>;
    pub fn settings(&self) -> Settings; pub fn update(&self, f: impl FnOnce(&mut Settings)) -> bool /*enabled changed*/;
    pub fn save(&self, force: bool) -> std::io::Result<()>;
    // CRUD, import/export: the same set as ffi::Core today (exceptions, autoreplace, learned, import_file, export_file)
}
// crates/core/src/inject.rs — moved from crates/mac/src/inject.rs (OS-free part)
pub enum Step { Key(u16), Text(Vec<u16>), Original }
pub fn plan(delete: usize, insert: &str, repost: Option<(u16, bool, bool)>, layout: Lang, km: &KeyMap, max_units: usize) -> Vec<Step>;
```

- `max_units`: 20 на macOS (`CGEventKeyboardSetUnicodeString`), 1 на Windows (одна пара `INPUT` на UTF-16-юнит).
- `Store::default_dir()`: под `cfg(windows)` используется `%APPDATA%\TabSwitcher`, на macOS — без изменений.
- В mac остаются потоки, тап, TIS, AX, буфер обмена и обёртки UniFFI, которые делегируют в `Session`. Публичный FFI не меняется.
- Tests: существующие тесты round-trip FFI и `inject` переезжают вместе с кодом и проходят; `crates/mac` становится меньше.
- Commit `refactor: move platform-neutral service logic into core::session`.

### Task 21: Settings v2 и миграция хранилища (M)

Files: `crates/core/src/{settings,store,io,learn}.rs`, `crates/mac/src/ffi.rs`.

```rust
pub struct Settings {
    // v1 fields unchanged (excluded_apps stays: downgrade-safe "off" list)
    pub version: u32,                        // 2
    pub languages: Vec<Lang>,                // active set; empty = auto (installed layouts with a model, max 4)
    pub layouts: BTreeMap<Lang, String>,     // chosen source id per language: mac TIS id, Windows HKL hex "04190419"
    pub apps: BTreeMap<String, AppProfile>,  // Task 27
    pub hint: bool,                          // Task 29, false
}
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AppProfile { pub manual_only: bool, pub early_switch: Option<bool>, pub strict: bool, pub key_delay_us: Option<u32> }
```

- Загрузка v1: `#[serde(default)]` уже даёт значения по умолчанию; `version` поднимается до 2 при первом сохранении. Отдельный код миграции нужен только для `app_prior.csv`.
- `app_prior.csv` v2: длинный формат `app,lang,count`. Читатель понимает оба заголовка (`app,en,ru` → по две строки); писатель пишет v2. При откате старая версия увидит неизвестный заголовок, сохранит `.bak` и начнёт приоритеты заново. Это допустимо: данных пользователя там нет, только счётчики.
- `learned.csv` формат не меняет: коды языков уже ISO.
- Лимит: `languages.len() ≤ 4`, иначе ошибка валидации в `Session::update`. Причина: каждый лишний кандидат добавляет ложные переключения и стоимость `decide`.
- Tests: v1 `settings.toml` из волны 1 (фикстура) загружается и сохраняется как v2; v1 `app_prior.csv` → v2 round-trip; при откате (v2 `settings.toml`, прочитанный структурой v1 из теста-копии) поля v1 сохраняются.
- Commit `feat(core): settings v2 and app_prior migration`.

---

## Трек 3. Качество коррекции (M1)

Каждая задача: улучшение, ожидаемый прирост, как его измеряет eval и бюджет производительности. Константы с однострочным комментарием о причине выбора подбираются на eval. Улучшение принимается, только если выполнены планки из Global Constraints и пословный `eval.tsv` не деградировал.

### Task 22: Токены, которые никогда не конвертируются (S)

Files: `crates/core/src/{engine,detect}.rs`, `crates/core/tests/data/tokens.txt` (из Task 18).

- Проблема: `@`, `/`, `_`, `=` — не буквы ни в одной раскладке, поэтому движок считает их границей слова. `user@mail.com` режется на `user` и `mail.com`, и каждый кусок решается отдельно.
- Rules:
  - Граница-«склейка» (glue): символ из `@ / \ _ = & # % + * ~ | < > ^ $`, который на этой клавише не буква ни в одной активной раскладке. На glue-границе движок не переключает и ставит флаг `in_token = true`. Пока флаг стоит (до пробела, Tab или Return), автопереключение и раннее переключение выключены. Если слово перед glue уже переключено ранним переключением, ничего не откатывается: случай редкий, recall важнее не ломать.
  - Внутренняя заглавная после строчной в набранном (`getValue`, `iPhone`) → Keep. Цифры → Keep (как сейчас).
  - Символы `. , ; ' [ ] \``, которые в RU являются буквами, маркерами не считаются: иначе ломается `,k.lj` → `блюдо`.
- Метрика: `broken = 0` на `tokens` во всех сценариях (сейчас база из Task 18). Recall на `start_wrong` не падает больше чем на 0,1 п.п.
- Бюджет: O(len), < 0,5 мкс на слово.
- Commit `feat(core): never convert URLs, paths, emails and identifiers`.

### Task 23: Контекст — язык предыдущего слова как априор (M)

Files: `crates/core/src/{engine,detect}.rs`.

- `Engine` хранит `ctx: Option<Lang>` — язык последнего принятого или переключённого слова в текущем поле. Сбрасывается в `on_reset` (клик, смена приложения или фокуса); Return не сбрасывает. Слова при этом не хранятся.
- `decide`: при `ctx.prev == Some(cand)` порог для этого кандидата уменьшается на `CTX_BIAS`, при `ctx.prev == Some(typed_lang)` — увеличивается на `CTX_BIAS`. Порядок величины такой же, как у `APP_BIAS`; подбирается на фразовом eval.
- Почему не словные биграммы: биграммная модель на два языка — это 10–30 МБ и выход за бюджет памяти. Язык соседнего слова даёт основную часть выигрыша бесплатно.
- Ожидаемо: recall на `start_wrong`/`len≥3` +1–2 п.п. (слова у границы `MARGIN`), precision на `mixed` не ниже базы. На пословном `eval.tsv` (контекста нет) — без изменений.
- Бюджет: одно сравнение.
- Commit `feat(core): previous-word language prior`.

### Task 24: Короткие слова — ретро-исправление соседа (M)

Files: `crates/core/src/engine.rs`.

- Проблема: `z ghbitk` → `z пришёл`. Слово `я` длиной 1 никогда не переключается, а предложение начато в неправильной раскладке.
- Rule: когда слово `i` переключается на `X` (на границе или раньше), а `prev` удовлетворяет всем условиям — отделено ровно одним пробелом, сброса не было, само не переключалось, длина ≤ 3, его чтение в `X` входит в топ-`TOP_RETRO` (≈ 1 000) словаря `X`, набранная форма не входит в топ-1 000 своего языка и не является исключением, — один `Replace` удаляет `prev + пробел + слово i` и вставляет оба слова в `X`.
- Отмена (`on_convert_last`) возвращает оба слова; `undo` хранит длину `prev`. Обучение: `learn.undo` вызывается только для слова `i`.
- Ожидаемо: recall на срезе `len1-2` в `start_wrong` поднимается с ≈ 0 до ≥ 80%, общая precision ≥ 99,5%.
- Бюджет: один поиск в словаре.
- Обычной фразовой перепроверки на точке (перепечатать всё предложение) нет: поздняя перепечатка нескольких слов заметна глазу и рискованна при сдвинутой каретке, а измеряемый пробел закрывает ретро-исправление соседа.
- Commit `feat(core): retro-fix a short word before a switched one`.

### Task 25: Допуск опечаток в словарном поиске (M)

Files: `crates/core/src/{detect,layout}.rs`.

```rust
// layout.rs: physical neighbours by kVK position (ANSI/ISO letter block), static table
pub const NEIGHBORS: &[(u16, &[u16])];
// detect.rs
fn near_count(&self, m: &LangModel, w: &str, keys: &[(u16, bool, bool)], lang: Lang) -> Option<u64>; // best count at edit distance 1
```

- Кандидаты правки на расстоянии 1: замена на соседнюю клавишу (символ этой клавиши в раскладке `lang`), удаление одной буквы, перестановка соседних букв, удвоение буквы (`helo` → `hello`). Вставка произвольной буквы не входит (×33 поисков).
- Применяется только при длине ≥ 5 и ≤ 16 и только если ни одно чтение не найдено в словаре точно. Применяется к обоим чтениям: опечатка в правильной раскладке тоже перестаёт выглядеть мусором и не переключается.
- Score найденного = `dict_score(count) − TYPO_PENALTY`.
- Ожидаемо: срез `typo` в `start_wrong` даёт recall +5–15 п.п., срез `typo` в `start_right` — меньше `broken`. Принимается при приросте ≥ 5 п.п. и соблюдённой планке precision.
- Бюджет: ≤ 8·n + n поисков в fst (≈ 150 при n = 16, ≈ 45 мкс), только в неоднозначном случае; p99 `decide` ≤ 100 мкс на eval.
- Commit `feat(core): keyboard-aware typo tolerance`.

### Task 26: Умнее раннее переключение (S)

Files: `crates/core/src/detect.rs`.

- При `ctx.prev == Some(cand)` порог дорогой триграммы снижается с `PREFIX_TRI_COST` до `PREFIX_TRI_COST_CTX`. Условия «набранное не является префиксом ни одного слова» и «чтение начинает слово из топ-50 000» остаются.
- В режиме `strict` (профиль приложения, Task 27) раннее переключение выключено.
- Ожидаемо: `chars_late` на `start_wrong` уменьшается на ≥ 0,5 символа; `early_false = 0` на `eval.tsv`; `broken` на фразовом eval не растёт.
- Бюджет: без изменений (тот же обход префикса).
- Commit `feat(core): context-aware early switch`.

### Task 27: Профили приложений (M)

Files: `crates/core/src/{engine,settings}.rs`, `crates/mac/src/tap.rs`, `app/TABswitcher/Settings/AppsView.swift` (или текущий файл вкладки «Приложения»).

- `AppProfile` из Task 21: `manual_only` (автопереключения нет, хоткеи работают), `early_switch` (переопределение), `strict` (`MARGIN + STRICT_BIAS`, без раннего переключения), `key_delay_us` (переопределение для Electron/Java). `excluded_apps` остаётся «выключено полностью».
- Встроенные профили по умолчанию (применяются, если у пользователя нет своего): терминалы и IDE (`com.apple.Terminal`, `com.googlecode.iterm2`, `com.microsoft.VSCode`, `dev.zed.Zed`, `com.jetbrains.*` по префиксу; на Windows `windowsterminal.exe`, `code.exe`) получают `strict = true`. Список — константа в `settings.rs`.
- UI: таблица «Приложение — Режим (авто / только хоткей / выключено) — Раннее — Строгий — Задержка», добавление из запущенных приложений.
- Метрика: фразовый eval с `app = com.microsoft.VSCode` на `tokens.txt` + `mixed.txt` даёт `broken = 0`; без профиля цифры не меняются.
- Commit `feat: per-app profiles`.

### Task 28: Адаптивные пороги по отменам и ручным конвертациям (M)

Files: `crates/core/src/{learn,detect,store,io}.rs`.

```rust
// Evidence
fn margin_adj(&self, from: Lang, to: Lang) -> f32 { 0.0 }
// stats.csv: from,to,switches,undos,manual (counts only)
```

- На каждую пару: `undo_rate = undos / switches`, `miss_rate = manual / (switches + manual)`. Если `switches ≥ 50` и `undo_rate > 2%`, сдвиг увеличивается на `ADAPT_STEP` (0,05). Если `undo_rate < 0,5%` и `miss_rate > 10%`, сдвиг уменьшается. Пределы `[−0,3, +0,3]`. Когда `switches > 400`, все счётчики пары делятся пополам (затухание).
- `learning == false` → сдвиг 0 и счётчики не растут. «Очистить обучение» обнуляет и `stats.csv`.
- Метрика (фразовый eval, сценарий `adaptive`): симулированный пользователь отменяет каждое `broken` и вручную конвертирует каждое `missed` на «сленговом» корпусе (`mixed.txt` × 5 проходов). На 5-м проходе `broken` на ≥ 30% меньше, чем на 1-м, сдвиг в пределах, а сценарии с нулевой статистикой совпадают с базой.
- Бюджет: одно чтение из таблицы.
- Commit `feat(core): adaptive per-pair thresholds from undo and manual rates`.

### Task 29: Подсказка при низкой уверенности (S)

Files: `crates/core/src/engine.rs`, `crates/mac/src/{tap,ffi}.rs`, `app/TABswitcher/{AppModel,MenuBarView}.swift`.

- `Action::Hint(Lang)`: Keep, но `score(cand) − score(typed) > margin − HINT_BAND` (0,3), длина ≥ 3, `score(cand) ≥ MIN_OTHER`. Текст не меняется. mac передаёт событие слушателю `on_hint(lang_code)`, и иконка в меню на 1,5 с показывает код целевого языка. Хоткей конвертации последнего слова исправляет в одно нажатие (уже работает).
- Подчёркивание и HUD у каретки не делаем: позицию каретки через AX надёжно не получить в Electron и терминалах, оверлей отвлекает и стоит памяти.
- Настройка `hint`, по умолчанию выключена. Включать по умолчанию, если на фразовом eval среди срабатываний подсказки ≥ 50% — действительно слова не в той раскладке (печатается в таблице как `hint_precision`).
- Commit `feat: low-confidence hint in the menu bar`.

### Task 30: «Обучить на моём тексте» — явный импорт (S)

Files: `crates/core/src/learn.rs`, `crates/core/src/session.rs`, FFI, вкладка «Обучение».

```rust
pub fn learn_text(&mut self, text: &str) -> LearnReport; // { words_seen, added, skipped }
```

- Пользователь выбирает .txt файл. Текст разбивается на слова. Для каждого активного языка берутся слова, которые проходят `storable`, отсутствуют в словаре и встречаются в тексте ≥ 2 раз; они попадают в `learned` со счётом `LEARNED_K`. Текст нигде не сохраняется. При `learning == false` кнопка неактивна.
- Это вместо фонового «обучения на всём наборе»: пассивное обучение (`accepted`, 4 повтора) уже есть, а хранить больше набранного противоречит политике приватности.
- Метрика: на срезе имён и жаргона (`mixed.txt`, слова не из словаря) после `learn_text(mixed.txt)` `broken = 0`.
- Commit `feat: learn vocabulary from a text file`.

---

## Трек 2. Больше языков (M2)

Принцип: главная ценность — пары разных письменностей (кириллица ↔ латиница), там ошибка раскладки даёт явный мусор. В парах одной письменности (EN ↔ DE, RU ↔ UK) чтения совпадают на большинстве клавиш, а многие слова верны в обоих языках. Такие пары получают автопереключение, только если проходят планку на своём eval; иначе работают «только по хоткею». Решение хранится в коде, а не в настройках:

```rust
// crates/core/src/detect.rs — generated from eval results, reviewed by hand
pub enum PairMode { Auto, ManualOnly }
pub fn pair_mode(a: Lang, b: Lang) -> PairMode;
```

Цена лишнего языка: +1 вычисление `score` на слово (≈ 1–2 мкс) и на каждую клавишу раннего переключения; +1,5–2 МБ к размеру бинаря и DMG. Резидентная память почти не растёт: модели — чистые страницы `include_bytes!`, и словари неактивных языков не читаются. Главная цена — дополнительные возможности ложного переключения; её измеряет мультикандидатный eval.

### Task 31: build-models для N языков, нормализация частот, источники (M)

Files: `tools/build-models/{fetch.sh,fetch-wiki.sh,src/main.rs}`, `assets/models/ATTRIBUTION.md`.

- `LANGS` строится из `tabswitcher_core::layout::Lang::ALL`; алфавит берётся из `Lang::is_letter` (для EN добавляется `'`).
- Частоты нормализуются к числу на 10⁹ токенов корпуса: корпуса разного размера (у `kk` намного меньше, чем у `en`), а `FREQ_RATIO` сравнивает частоты между языками. Константы EN/RU подстраиваются один раз: приёмка — планка на `eval.tsv` и база фразового eval, а не побайтное совпадение.
- Источники и лицензии (всё в `ATTRIBUTION.md`):

| Язык | Источник | Лицензия |
|---|---|---|
| en, ru, uk, kk, de, fr, es, pl | hermitdave/FrequencyWords, `content/2018/<code>/<code>_full.txt` (OpenSubtitles) | CC BY-SA 4.0 |
| be | Википедия `bewiki-latest-pages-articles.xml.bz2`, частоты считает подкоманда `build-models count-wiki` (простое удаление разметки, только буквенные токены) | CC BY-SA 4.0 (текст Википедии) |
| предложения для eval | Tatoeba, пословные выгрузки | CC BY 2.0 FR |

- `fetch.sh` закрепляется на SHA коммита FrequencyWords (хвост Task 3); загрузка атомарна (`.part` + `mv`).
- Бюджет: dict + tri ≤ 2 МБ на язык (`TOP_WORDS` уменьшается для языков, где топ-200k не помещается), все модели ≤ 20 МБ (assert в инструменте вместо 8 МБ).
- Модель `kk` из субтитров маленькая: если пара `kk` не проходит eval, первым шагом попробовать добавить `kkwiki`, а не крутить константы.
- Commit `feat(tools): multi-language models with normalized frequencies`.

### Task 32: Мультикандидатный eval и `pair_mode` (M)

Files: `tools/build-models/src/gen_eval.rs`, `crates/core/tests/eval.rs`, `crates/core/tests/data/eval-<a>-<b>.tsv`, `crates/core/tests/data/eval-multi-<a>-<b>-<c>.tsv`, `crates/core/src/detect.rs` (`pair_mode`).

- `gen-eval --pair a:b --keymap <fixture>` генерирует пословный корпус той же структуры, что и `eval.tsv`. Ранги 1–100k и 200k–300k, по 1 500 строк на сторону, исключения и около 30 рукописных случаев на пару. Колонка 4 — ожидаемый язык (`keep` / `<code>`).
- `eval-multi`: для тройки (например en/ru/uk) слово набирается в раскладке A, ожидается конкретный B. Переключение на неверный язык считается ложным (снижает precision).
- `tests/eval.rs` обходит все файлы `eval-*.tsv` и печатает строку на пару: rows, precision, recall, `pair_mode`. Падает, если пара с `PairMode::Auto` ниже планки. Для `ManualOnly` только печатает.
- p99 `decide` при 2, 3 и 4 активных языках печатается; ≤ 100 мкс.
- Commit `test(core): per-pair and multi-candidate eval`.

### Task 33: macOS — N раскладок и вкладка «Языки» (M)

Files: `crates/mac/src/input_source.rs`, `crates/mac/src/{service,ffi}.rs`, `app/TABswitcher/Settings/LanguagesView.swift`.

- `Sources::find(settings)`: все включённые раскладки с языком из `Lang::ALL`. На каждый язык одна раскладка: из `settings.layouts`, иначе текущая, иначе первая. Активный набор: `settings.languages` или авто (≤ 4).
- FFI: `installed_layouts() -> [LayoutInfo { id, name, lang_code, active }]`, `set_languages([String])`, `set_layout(lang_code, id)`.
- UI «Языки»: список установленных раскладок, сгруппированный по языку, переключатели активности (не больше 4), выбор раскладки для языка, у каждой пары подпись «автоматически» или «только по хоткею» (из `pair_mode`). Если нужной раскладки нет, ссылка на System Settings › Keyboard › Input Sources.
- Перезапуск сервиса при смене набора. Удалённая из системы раскладка не роняет запуск: предупреждение и работа с оставшимися.
- Commit `feat(mac): N input sources and language settings`.

### Task 34: Кириллица — UK, BE, KK (M)

Files: `crates/core/src/layout.rs` (варианты `Uk`, `Be`, `Kk`, алфавиты, фикстуры), `crates/core/src/detect.rs` (`impossible` по языкам), модели, `eval-en-{uk,be,kk}.tsv`, `eval-ru-uk.tsv`, `eval-multi-en-ru-uk.tsv`.

- Алфавиты: uk `а-щ ь ю я є і ї ґ '` (апостроф внутри слова); be `а-я ё і ў '` без `и щ ъ`; kk — русский алфавит плюс `ә ғ қ ң ө ұ ү һ і`.
- `impossible` строится по данным: начальные буквы и биграммы, которых нет в топ-200k языка, отбираются инструментом (`build-models impossible <code>` печатает кандидатов) и вписываются руками; проверка по eval.
- Фикстуры: дампы раскладок macOS (`Ukrainian-PC`, `Belarusian`, `Kazakh`) инструментом `cargo run -p tabswitcher-mac --example dump_layouts` (UCKeyTranslate → Rust-таблица) и Windows-эквиваленты (Task 40).
- Ожидаемо: en ↔ uk/be/kk — `Auto`; ru ↔ uk — вероятно `ManualOnly` (общая лексика). Решает eval.
- Транслитерацию для UK, BE и KK не делаем: запроса нет.
- Commit `feat(core): Ukrainian, Belarusian and Kazakh`.

### Task 35: Латиница — DE, FR, ES (M)

Files: как в Task 34; `eval-ru-{de,fr,es}.tsv`, `eval-en-{de,fr,es}.tsv`.

- Алфавиты: de `a-z ä ö ü ß`; fr `a-z à â æ ç é è ê ë î ï ô œ ù û ü ÿ` и `'`; es `a-z á é í ñ ó ú ü`.
- Буквы с диакритикой на базовом уровне (DE `;'[`, ES `;`, FR — цифровой ряд AZERTY) уже покрываются таблицами `(keycode, lo, hi)`. Мёртвые клавиши (FR `^`, ES `´`) остаются вне буфера: на них движок сбрасывает слово, как сейчас на неизвестных клавишах.
- Ожидаемо: ru ↔ de/fr/es — `Auto`; en ↔ de/fr/es — `ManualOnly`, кроме случая, когда eval покажет иное (QWERTZ и AZERTY дают отличия `y/z`, `a/q`, `w/z`, `m`).
- Commit `feat(core): German, French and Spanish`.

### Task 36: Польский и уровень AltGr/Option в KeyMap (M)

Files: `crates/core/src/{layout,engine}.rs`, `crates/mac/src/{input_source,tap}.rs`.

```rust
impl KeyMap { pub fn set_alt(&mut self, lang: Lang, rows: &[(u16, char, char)]); pub fn alt_char_for(&self, lang: Lang, keycode: u16, shift: bool) -> Option<char>; }
```

- Польские буквы `ą ć ę ł ń ó ś ź ż` в раскладке Polish Programmers (Windows) и Polish Pro (macOS) набираются через AltGr/Option. Без уровня alt каждое такое слово сбрасывает буфер.
- Engine: `opt` без `cmd`/`ctrl`, если `alt_char_for(layout, …)` — буква, считается буквенной клавишей; иначе сброс, как сейчас. На Windows AltGr приходит как `ctrl+alt` и приводится к `opt` в `crates/win` (Task 40).
- mac `rows()` дополнительно снимает уровень Option (`optionKey >> 8`) для активных раскладок.
- Пара: ru ↔ pl (`Auto`, если пройдёт); en ↔ pl на Programmers совпадает на базовом уровне, поэтому `ManualOnly`.
- Commit `feat(core): Polish and AltGr/Option key level`.

### Task 37: Варианты раскладок — Dvorak, Colemak, RU фонетическая (S)

Files: `crates/core/src/layout.rs` (фикстуры `dvorak`, `colemak`, `ru_phonetic`), `eval-en_dvorak-ru.tsv`, `eval-en-ru_phonetic.tsv`.

- Новых `Lang` нет: таблица `KeyMap` для EN или RU берётся из реально выбранной раскладки (UCKeyTranslate / ToUnicodeEx). Задача добавляет фикстуры и eval, чтобы планка проверялась и для этих вариантов.
- Фонетическая RU (`ЯВЕРТЫ`) с US даёт похожие чтения (`a` ↔ `а`): ожидаемо `ManualOnly`, если eval не покажет иное.
- Commit `test(core): Dvorak, Colemak and Russian phonetic fixtures`.

---

## Трек 1. Windows (M3)

Рекомендованные решения (одна строка — почему):

- Перехват: **`WH_KEYBOARD_LL`** — только он умеет глушить клавишу, нужную для замены и повтора; Raw Input только читает.
- Мышь: **Raw Input (`RIDEV_INPUTSINK`)** для сброса по клику — пассивное чтение не тормозит курсор, в отличие от `WH_MOUSE_LL`, который вызывается на каждое движение.
- Ввод текста: **`SendInput` + `KEYEVENTF_UNICODE`**, backspace как `VK_BACK`; всё помечается `dwExtraInfo = 0x54414253` и игнорируется хуком.
- Переключение раскладки: **`PostMessageW(hwnd_focus, WM_INPUTLANGCHANGEREQUEST, 0, hkl)`** — `ActivateKeyboardLayout` меняет раскладку только своего потока, а раскладки в Windows привязаны к потоку.
- Таблица клавиш: **`MapVirtualKeyExW(scan, MAPVK_VSC_TO_VK_EX, hkl)` + `ToUnicodeExW(..., wFlags = 0x4, hkl)`** — флаг 0x4 (Windows 10 1607+) не портит состояние мёртвых клавиш в ядре.
- Коды клавиш: **scancode → kVK macOS** статической таблицей в `crates/win` — ядро, `RESET_KEYS` и строки хоткеев в `settings.toml` остаются без изменений и переносимы.
- Оболочка: **Tauri v2** — трей на Rust в том же процессе, окно настроек на WebView2 создаётся по требованию и уничтожается при закрытии, поэтому в простое WebView2 не висит. Вызовы ядра идут напрямую через `core::session` без FFI. Бандлер NSIS и подписанный обновлятор идут в комплекте. Цена — HTML/CSS/vanilla JS без Node-сборки. Альтернатива (WinUI 3) — в «Решениях за владельцем».
- Пакет: **NSIS через бандлер Tauri, установка на пользователя без прав админа** + winget + Scoop. MSIX не делаем: виртуализация `%APPDATA%` и ограничения автозапуска, а Store не нужен.
- Подпись: **SignPath Foundation** (бесплатно для OSS). Без подписи SmartScreen и антивирусы с эвристикой «хук + SendInput = кейлоггер» заблокируют бету. Варианты — в «Решениях за владельцем».
- Обновления: **`tauri-plugin-updater`** (Ed25519, статический `latest.json` на GitHub Pages рядом с `appcast.xml`); семантика как у Sparkle — спрашивать на втором запуске, из исходников без обновлятора.

### Task 38: Windows CI и переносимость ядра (S)

Files: `.github/workflows/ci.yml`, `Cargo.toml`, `crates/mac/src/lib.rs`, `crates/win/{Cargo.toml,src/lib.rs}`.

- `crates/win` (package `tabswitcher-win`) — пустой крейт с `#![cfg(windows)]`. В `crates/mac/src/lib.rs` — `#![cfg(target_os = "macos")]`. Так `cargo clippy --workspace` проходит на обеих ОС без `--exclude`.
- Джоб `windows` на `windows-2025`: `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo check --target aarch64-pc-windows-msvc -p tabswitcher-win`. `fmt` проверяет только mac-джоб.
- Починить то, что вскроется в ядре: пути `include_bytes!`, `Store::default_dir`, разделители путей в тестах, временные каталоги, CRLF в фикстурах (`.gitattributes`: `*.tsv *.txt text eol=lf`).
- Acceptance: оба джоба зелёные.
- Commit `ci: Windows job; core builds and tests on Windows`.

### Task 39: Спайк — хук, порядок ввода, переключение, память оболочки (M)

Files: `crates/win/examples/spike.rs`, `docs/windows.md`.

Ответить цифрами до основной работы:
1. Латентность колбэка `WH_KEYBOARD_LL` (кольцевой буфер, как фича `perf` на mac) при наборе 8+ символов/с.
2. Порядок при быстром наборе: после того как хук проглотил пробел и запустил `SendInput` из рабочего потока, попадают ли следующие реальные клавиши раньше замены? Проверяется схема «буфер и повтор» из Task 41.
3. `WM_INPUTLANGCHANGEREQUEST` в Блокноте, Word, Chrome, Telegram Desktop, Windows Terminal, conhost (`cmd.exe`), VS Code, окне UWP (Параметры). Через сколько мс `GetKeyboardLayout(thread)` меняется; где не работает.
4. Private working set процесса Tauri v2 только с треем (окно ни разу не открывалось; окно открыто и закрыто) против голого Win32-трея. Порог: Tauri ≤ 20 МБ в простое, иначе — Win32-трей и отдельный процесс настроек (записать в `docs/windows.md` как изменённое решение).
- Acceptance: `docs/windows.md` с таблицей ответов и окончательным выбором по пунктам 2 и 4.
- Commit `docs: Windows input spike results`.

### Task 40: `crates/win` — хук, коды клавиш, раскладки (L)

Files: `crates/win/src/{hook,keycodes,layouts}.rs`, `crates/win/examples/dump_layouts_win.rs`. Deps: `windows` (features: `Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_WindowsAndMessaging`, `Win32_UI_TextServices`, `Win32_System_Threading`, `Win32_Foundation`).

```rust
pub fn scan_to_kvk(scan: u16, extended: bool) -> Option<u16>;   // static table, ~70 entries
pub struct Layouts { /* Vec<(Lang, HKL)> per active set */ }
impl Layouts {
    pub fn find(settings: &Settings) -> Result<Layouts, String>; // GetKeyboardLayoutList; Lang by PRIMARYLANGID(LOWORD(hkl))
    pub fn current(&self) -> Option<Lang>;    // GetKeyboardLayout(GetWindowThreadProcessId(focus thread))
    pub fn keymap(&self) -> Result<KeyMap, String>; // ToUnicodeExW flag 0x4, levels: none / shift / AltGr (Task 36)
}
```

- Хук ставится на отдельном потоке с собственным циклом сообщений, приоритет `THREAD_PRIORITY_ABOVE_NORMAL`. В колбэке: пропустить `LLKHF_INJECTED` с нашим тегом; любой другой `LLKHF_INJECTED` (чужой `SendInput`, `VK_PACKET`) → `on_reset`; scancode → kVK; модификаторы из `GetAsyncKeyState` не читать, состояние собирается из самих событий. Пара LCtrl + RAlt → `opt` (AltGr).
- Caps Lock на Windows: Caps + Shift даёт строчную. `crates/win` передаёт в движок `shift = shift ^ (caps && буквенная клавиша)` и `caps = false`; ядро не меняется.
- Двойной Shift и хоткеи — тот же разбор `hotkey`. Модуль `hotkey.rs` переносится из `crates/mac` в `core` (он чистый). Имена модификаторов: `cmd` = Win, `opt` = Alt, `ctrl` = Ctrl. Значения по умолчанию на Windows не используют Ctrl+Alt (это AltGr в PL/DE): `#[cfg(windows)]` в `Settings::default()`, конкретные сочетания выбираются по списку горячих клавиш Windows, Office и браузеров и записываются в задачу.
- Раскладка: `GetGUIThreadInfo(0)` → `hwndFocus` → поток → `GetKeyboardLayout`. Вызывается на каждую клавишу: дёшево, без межпроцессных вызовов. Неизвестный HKL (IME: японский, китайский, корейский TSF) → движок неактивен.
- Сторож: если `LowLevelHooksTimeout` превышен, Windows 7+ молча снимает хук. Раз в 5 с, если `GetLastInputInfo` сдвинулся, а колбэк не вызывался, хук переустанавливается и событие логируется.
- `dump_layouts` печатает Rust-таблицы для фикстур ядра (Task 34–37).
- Tests: `scan_to_kvk` для всего буквенного блока и `RESET_KEYS`; `#[ignore]` тест строит `KeyMap` с живой системы.
- Commit `feat(win): keyboard hook, keycodes and layouts`.

### Task 41: `crates/win` — ввод, повтор, переключение (M)

Files: `crates/win/src/{inject,service}.rs`.

- `inject::post(steps)`: `core::inject::plan(..., max_units = 1)` → массив `INPUT` → один вызов `SendInput` на рабочем потоке (не в колбэке).
- «Буфер и повтор» (порядок при быстром наборе): пока действие выполняется (`in_flight`), хук глушит реальные нажатия и складывает `(vk, scan, flags)` в очередь. После замены рабочий поток отправляет их тем же `SendInput` с тегом `REPLAY`. Хук на них не реагирует как на синтетику, но передаёт в движок (это набор пользователя). Ограничение — 64 события, при переполнении сброс и пропуск. Если спайк (Task 39) показал, что порядок сохраняется и без этого, схему упростить.
- Переключение: `PostMessageW(hwndFocus, WM_INPUTLANGCHANGEREQUEST, 0, hkl)`, кэш раскладки обновляется сразу (контракт движка), ожидание ≤ 100 мс, пока `GetKeyboardLayout` не совпадёт (аналог `switch_target` на mac). Не совпало — событие «раскладку не переключить в этом окне», текст всё равно заменяется, следующее слово решается заново.
- `Service::start(store_dir)` на `core::session::Session`; сохранение раз в 30 с и при выходе.
- Tests: план → `INPUT` (порядок, флаги, тег); очередь повтора (переполнение, порядок).
- Commit `feat(win): injection with replay queue and layout switching`.

### Task 42: `crates/win` — пароли, повышенные окна, приложения, мышь, IME (M)

Files: `crates/win/src/{focus,secure}.rs`.

- Приложение: `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` → `QueryFullProcessImageNameW` → имя exe в нижнем регистре (`telegram.exe`); для `applicationframehost.exe` — AUMID окна. Смена → `on_reset`. Не на каждое нажатие.
- Поля паролей (аналог Secure Input): (1) дёшево — `ES_PASSWORD` в `GWL_STYLE` у `hwndFocus` для классических Edit; (2) UI Automation — обработчик `AddFocusChangedEventHandler` на отдельном MTA-потоке кэширует `UIA_IsPasswordPropertyId` в `AtomicBool`. В колбэке хука UIA не вызывается.
- Риск UIA: регистрация клиента UIA включает дерево доступности в Chromium-браузерах, а это стоит им памяти и CPU. Поэтому UIA за настройкой «Распознавать поля паролей в браузерах» (по умолчанию включена), с пояснением в UI. Без неё в браузерах работает только (1).
- Повышенные окна (UIPI): `OpenProcess` + `GetTokenInformation(TokenElevation)` для приложения на переднем плане; повышенное → движок на паузе, иконка «пауза: окно администратора». `uiAccess` не делаем в 2.1 (нужны подпись и установка в Program Files).
- Мышь: Raw Input, кнопки → `on_reset`.
- IME и TSF: раскладка вне активного набора → неактивно (Task 40); `VK_PROCESSKEY` (229) → `on_reset`.
- Безопасный рабочий стол (UAC, экран входа) хук не видит — ничего делать не нужно.
- Commit `feat(win): password fields, elevated windows, app tracking`.

### Task 43: Оболочка Windows — Tauri v2, трей и настройки (L)

Files: `app-win/src-tauri/{Cargo.toml,tauri.conf.json,src/main.rs,capabilities/*.json}`, `app-win/ui/{index.html,style.css,app.js}`. Крейт `tabswitcher-win-app` в workspace, но не в `default-members` (на mac не собирается без надобности).

- Процесс: одна копия (`tauri-plugin-single-instance` — две копии хука дают двойную конвертацию), автозапуск через `tauri-plugin-autostart` (HKCU `Run`).
- Трей: иконка состояния (активно / пауза / окно администратора), меню: вкл/пауза, текущая раскладка, последние 5 переключений (только память), «Настройки…», «Выход».
- Окно настроек создаётся при открытии и уничтожается при закрытии. Вкладки те же, что на mac: Основные, Языки, Хоткеи, Исключения, Автозамена, Обучение, Приложения, Импорт и экспорт, О программе. Команды Tauri — тонкие обёртки над `core::session`.
- UI: статический HTML/CSS/JS без сборщика, шрифт Segoe UI Variable, системная тема (светлая/тёмная), Mica через эффекты окна Tauri. Перед вёрсткой применить skill `impeccable`: контраст ≥ 4,5:1, `prefers-reduced-motion`, полная работа с клавиатуры. Язык UI русский.
- Безопасность: CSP без внешних источников, capabilities только на свои команды, без `shell` и `fs` плагинов (файлы импорта и экспорта — через диалоги `tauri-plugin-dialog`, путь передаётся в Rust).
- Acceptance: `cargo tauri build` даёт установщик; трей появляется, настройки открываются и закрываются; после закрытия процессы `msedgewebview2.exe` завершаются (проверка в Диспетчере задач).
- Commit `feat(win-app): Tauri tray and settings`.

### Task 44: Установщик, подпись, обновления, winget и Scoop (M)

Files: `.github/workflows/release.yml` (джоб `windows`), `packaging/winget/*.yaml`, `packaging/scoop/tabswitcher.json`, `docs/RELEASING.md`.

- По тегу: `windows-2025`, сборка x64 и arm64 (`--target aarch64-pc-windows-msvc`), NSIS `installMode: currentUser`, артефакты `TabSwitcher-<v>-x64-setup.exe` и `TabSwitcher-<v>-arm64-setup.exe` плюс `.sha256`.
- Подпись при наличии секретов: SignPath (`signpath/github-action-submit-signing-request`, закреплённый SHA). Без секретов — неподписанная сборка с пометкой в релизе и инструкцией «Подробнее → Выполнить в любом случае».
- Обновления: `latest.json` (версия, URL, подпись Ed25519 из `TAURI_SIGNING_PRIVATE_KEY`) выкладывается в Pages вместе с `appcast.xml`. Фича `updater` включается только в релизном джобе.
- winget: манифест генерируется `wingetcreate` и печатается в summary; PR в `microsoft/winget-pkgs` первый раз руками. Scoop: свой bucket-репозиторий, манифест с `autoupdate` по GitHub Releases.
- Ложные срабатывания антивирусов: после первого релиза отправить файлы в Microsoft Defender (портал отправки файлов для разработчиков); процедура описана в `RELEASING.md`.
- Commit `ci: Windows installer, signing, updater feed, winget and Scoop`.

### Task 45: Проверка Windows — память, латентность, ручная матрица (S)

Files: `docs/perf.md` (раздел Windows).

- Private working set через 1 мин простоя (окно закрыто, 2 и 4 активных языка) ≤ 25 МБ; CPU в простое ≈ 0%; p99 колбэка хука (фича `perf`) при живом наборе ≤ 1 мс.
- Ручная матрица (x64 и ARM64): Блокнот, Word, Chrome, Edge, Firefox, Telegram Desktop, VS Code, Windows Terminal, `cmd.exe`, приложение UWP (Параметры), окно администратора (пауза), поле пароля в Chrome и в классическом Win32 (пауза), японский IME (неактивно). Сценарий тот же, что в разделе «Проверка» волны 1, пункт 3.
- Commit `perf(win): measure and document Windows resource usage`.

---

## Решения за владельцем

1. **Developer ID для macOS ($99/год).** Рекомендация: да, до включения Sparkle — иначе каждое обновление сбрасывает права. Без него: обновление переустановкой, Sparkle не компилируется (Task 15).
2. **Подпись Windows.** (a) SignPath Foundation — бесплатно для OSS, сертификат на фонд, нужны заявка и сборка в CI (рекомендуется); (b) Certum Open Source Code Signing — недорогой сертификат на разработчика, облачный ключ SimplySign, проще в CI не встраивается; (c) Azure Trusted Signing — около $10/мес, но для частных лиц доступен ограниченному числу стран; проверить на момент заявки; (d) бета без подписи — SmartScreen и антивирусы почти наверняка помешают.
3. **UI настроек Windows.** Рекомендация: Tauri v2 (Rust в одном процессе, 0 МБ WebView в простое, NSIS и обновлятор в комплекте). Альтернатива — WinUI 3 (самый нативный вид, но C#/.NET или C++/WinRT, зависимость от Windows App SDK и отдельный процесс настроек ради памяти). Решение подтверждается цифрами спайка (Task 39).
4. **Первый набор языков в 2.0.** Рекомендация: UK, BE, KK (основная аудитория — русскоязычные пользователи и соседи) + DE и PL (эмиграция). FR и ES — вторым заходом. Каждый язык — около +1,8 МБ к DMG и отдельный eval.
5. **Подсказка при низкой уверенности (Task 29).** По умолчанию выключена; включается автоматически, только если на eval `hint_precision ≥ 50%`. Если хочется HUD у каретки вместо значка в меню — это отдельная работа с низкой надёжностью в Electron и терминалах.

## Риски

- **Порядок ввода на Windows.** В Windows нет аналога ввода через proxy тапа: замена может встать после следующих реальных клавиш. Митигация — «буфер и повтор» (Task 41), проверка спайком до основной работы.
- **Переключение раскладки на Windows** не работает в части окон (conhost, некоторые UWP, повышенные). Текст заменяется, раскладка — нет; пользователь видит предупреждение. Матрица в Task 45.
- **Антивирусы и SmartScreen**: LL-хук + `SendInput` выглядят как кейлоггер. Подпись, открытый код, отправка в Defender до анонса.
- **UIA и Chromium**: включение доступности в браузерах стоит им ресурсов (Task 42, за настройкой).
- **Пары одной письменности** почти наверняка не пройдут планку — и это ожидаемо: они работают по хоткею (`pair_mode`), но пользователи могут ждать автоматики. Это нужно честно описать на сайте.
- **Качество моделей** для `kk` (маленький корпус субтитров) и `be` (только Википедия, книжная лексика): eval может не пройти; запасной вариант — `ManualOnly` для пары.
- **Рост бинаря** до ~20 МБ моделей. Резидентная память почти не растёт (неактивные словари не читаются), но DMG и установщик тяжелеют. Это осознанная цена: качать модели по сети нельзя по Global Constraints.
- **Нормализация частот** (Task 31) сдвигает скоринг EN/RU, поэтому повторная подстройка констант может задержать M2. Приёмка — по планке и базе eval, а не побайтно.
- **Нет постоянной Windows-машины**: ARM64 в виртуалке на Mac плюс x64 в CI; ручная x64-матрица хотя бы раз на реальном железе.
- **Две оболочки** (SwiftUI и Tauri) удваивают работу над UI для каждой новой настройки. Митигация: вся логика — в `core::session`, оболочки только отображают.

## Проверка (end-to-end)

1. macOS CI и Windows CI зелёные: `fmt`, `clippy -D warnings`, `cargo test --workspace`.
2. `cargo test --release -p tabswitcher-core --test eval -- --nocapture`: все пары `Auto` выше планки, `ManualOnly` напечатаны; p99 `decide` ≤ 100 мкс при 4 языках.
3. `cargo test --release -p tabswitcher-core --test eval_engine -- --nocapture`: precision ≥ 99,5% во всех сценариях, recall не ниже базы из `docs/eval.md`, `broken = 0` на `tokens`, прирост по срезам `len1-2`, `typo` и `chars_late` не ниже заявленного в Tasks 23–26.
4. macOS вручную: сценарий волны 1 (TextEdit, Safari, Telegram, Terminal, VS Code) плюс `z ghbitk` → `я пришёл`, `user@mail.com` и `getValue` не трогаются, в VS Code раннее переключение выключено, с включённым UK набор `ghsdsn` → `привіт` в раскладке UK при активном наборе en/uk.
5. Обновление с v0.1.x: `settings.toml` v1 и `app_prior.csv` v1 подхватываются, выученные слова на месте; откат на v0.1.x не роняет приложение.
6. `docs/perf.md`: macOS phys_footprint ≤ 30 МБ при 4 языках, p99 реального тапа ≤ 1 мс; Windows private WS ≤ 25 МБ, p99 хука ≤ 1 мс.
7. Windows: установщик ставится без прав админа на чистые Windows 11 x64 и ARM64, ручная матрица Task 45 пройдена, обновление с `beta.1` на `beta.2` через `latest.json` проходит, `winget install` и `scoop install` ставят ту же сборку.

## Принятые решения (2026-12-14)

1. Developer ID пока не покупаем: релизы без подписи, Sparkle выключен, обновление переустановкой (Task 15 закрыт этим решением).
2. Windows выходит как бета без подписи (вариант d); в README и на сайте честное предупреждение про SmartScreen. Заявка в SignPath Foundation позже.
3. UI настроек Windows: Tauri v2.
4. Первый набор языков: UK, BE, KK, DE, PL. FR и ES вторым заходом.
5. Подсказка при низкой уверенности выключена по умолчанию.
6. Windows-артефакты едут в том же релизе `v0.2.0` с пометкой beta.
