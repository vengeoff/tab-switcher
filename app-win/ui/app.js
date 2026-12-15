// Tab Switcher for Windows: settings. Each control calls a Tauri command; files are picked by
// native dialogs in Rust. No innerHTML: list items are user text.
"use strict";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

/** Element with attributes (on* = listeners) and children (strings become text). */
function h(tag, attrs = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k.startsWith("on")) el.addEventListener(k.slice(2), v);
    else if (typeof v === "boolean") el.toggleAttribute(k, v);
    else if (v != null) el.setAttribute(k, v);
  }
  el.append(...kids.flat().filter((k) => k != null));
  return el;
}

let st = { settings: null };

function toast(text, ok = false) {
  const t = $("toast");
  t.textContent = text;
  t.classList.toggle("ok", ok);
  t.setAttribute("role", ok ? "status" : "alert");
  t.hidden = false;
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => (t.hidden = true), ok ? 3000 : 8000);
}

/** Invokes `cmd`; on failure shows the message and returns undefined. */
async function call(cmd, args) {
  try {
    return await invoke(cmd, args);
  } catch (e) {
    toast(String(e));
  }
}

async function update(patch) {
  const s = await call("update", { patch });
  if (s) st.settings = s;
  renderSettings();
  return s;
}

function confirmDialog(title, text, ok) {
  const d = $("confirm");
  $("confirm-title").textContent = title;
  $("confirm-text").textContent = text;
  $("confirm-ok").textContent = ok;
  d.returnValue = "";
  d.showModal();
  return new Promise((done) => d.addEventListener("close", () => done(d.returnValue === "ok"), { once: true }));
}

function switchInput(id, checked, onchange, describedby) {
  return h("input", { type: "checkbox", role: "switch", id, checked, "aria-describedby": describedby, onchange });
}

/** A settings row: label (+ description) and a control. */
function row(id, title, desc, control) {
  const d = desc ? id + "-d" : null;
  if (d) control.setAttribute("aria-describedby", d);
  return h("div", { class: "row" }, h("div", {}, h("label", { for: id }, title), desc && h("p", { id: d }, desc)), control);
}

// Tabs: arrows, Home and End move between them (vertical tablist).

const tabs = [...document.querySelectorAll('[role="tab"]')];
const loaders = { exceptions: loadExceptions, autoreplace: loadAutoreplace, learned: loadLearned };

function select(tab, focus = true) {
  for (const t of tabs) {
    const on = t === tab;
    t.setAttribute("aria-selected", on);
    t.tabIndex = on ? 0 : -1;
    $(t.getAttribute("aria-controls")).hidden = !on;
  }
  if (focus) tab.focus();
  loaders[tab.id.slice(2)]?.();
}

$("tabs").addEventListener("click", (e) => e.target.closest('[role="tab"]') && select(e.target.closest('[role="tab"]')));
$("tabs").addEventListener("keydown", (e) => {
  const i = tabs.indexOf(document.activeElement);
  const to = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: tabs.length - 1 }[e.key];
  if (to === undefined) return;
  e.preventDefault();
  select(tabs[(to + tabs.length) % tabs.length]);
});

// Основные

const GENERAL = [
  ["enabled", "Исправлять раскладку"],
  ["auto_switch", "Переключать автоматически", "Слово исправляется после пробела, знака препинания или Enter."],
  ["early_switch", "Исправлять посреди слова", "Не дожидаясь конца слова, если раскладка явно неверная."],
  ["fix_two_capitals", "Исправлять ДВе заглавные буквы"],
  [
    "browser_passwords",
    "Распознавать поля пароля в браузерах",
    "Чтобы не исправлять пароли в Chrome, Edge и Firefox. Для этого включаются специальные возможности браузера, он расходует немного больше памяти.",
  ],
];

function renderSettings() {
  const s = st.settings;
  const off = !s;
  $("general").replaceChildren(
    ...GENERAL.map(([k, title, desc]) =>
      row("s-" + k, title, desc, switchInput("s-" + k, !!s?.[k], (e) => update({ [k]: e.target.checked }))),
    ),
  );
  for (const el of $("general").querySelectorAll("input")) el.disabled = off;
  // Builds without an update signing key have no updater, so no switch.
  if (st.updater)
    $("general").append(
      row(
        "s-updates",
        "Проверять обновления",
        "Раз при запуске. Найденное обновление устанавливается только после вашего подтверждения.",
        switchInput("s-updates", st.check_updates, async (e) => {
          if ((await call("set_check_updates", { on: e.target.checked })) === undefined) e.target.checked = !e.target.checked;
          else st.check_updates = e.target.checked;
          renderPrivacy();
        }),
      ),
    );
  $("learning").checked = !!s?.learning;
  $("learning").disabled = off;
  $("learn-text").disabled = off || !s.learning;
  renderLangs();
  renderHotkeys();
  renderApps();
}

$("learning").addEventListener("change", (e) => update({ learning: e.target.checked }));
$("autostart").addEventListener("change", async (e) => {
  if ((await call("set_autostart", { on: e.target.checked })) === undefined) e.target.checked = !e.target.checked;
});
$("warnings-hide").addEventListener("click", () => ($("warnings").hidden = true));

// Языки

const LANG_NAMES = {
  en: "Английский",
  ru: "Русский",
  uk: "Украинский",
  be: "Белорусский",
  kk: "Казахский",
  de: "Немецкий",
  fr: "Французский",
  es: "Испанский",
  pl: "Польский",
};
let startLangs = null;

function renderLangs() {
  const active = st.settings?.languages ?? [];
  startLangs ??= active.join();
  const box = $("langs");
  box.replaceChildren(
    box.querySelector("legend"),
    ...st.langs.map((code) =>
      h(
        "div",
        { class: "row" },
        h("label", { for: "lang-" + code }, LANG_NAMES[code] ?? code.toUpperCase()),
        h("input", {
          type: "checkbox",
          id: "lang-" + code,
          checked: active.includes(code),
          disabled: !st.settings,
          onchange: (e) => {
            const next = st.langs.filter((c) => (c === code ? e.target.checked : active.includes(c)));
            update({ languages: next });
          },
        }),
      ),
    ),
  );
  $("langs-restart").hidden = active.join() === startLangs;
}

$("restart").addEventListener("click", () => call("restart"));

// Хоткеи. Codes are macOS kVK (the core's positional codes); modifiers: cmd = Win, opt = Alt.

const ACTIONS = [
  ["hotkey_convert_last", "Исправить последнее слово"],
  ["hotkey_convert_selection", "Исправить выделенный текст"],
  ["hotkey_transliterate", "Транслитерировать выделенный текст"],
  ["hotkey_toggle_case", "Сменить регистр выделенного текста"],
  ["hotkey_pause", "Пауза"],
];

// KeyboardEvent.code → kVK, as crates/win/src/keycodes.rs maps scancodes.
const KVK = {
  KeyA: 0, KeyS: 1, KeyD: 2, KeyF: 3, KeyH: 4, KeyG: 5, KeyZ: 6, KeyX: 7, KeyC: 8, KeyV: 9,
  Backquote: 10, KeyB: 11, KeyQ: 12, KeyW: 13, KeyE: 14, KeyR: 15, KeyY: 16, KeyT: 17,
  Digit1: 18, Digit2: 19, Digit3: 20, Digit4: 21, Digit6: 22, Digit5: 23, Equal: 24, Digit9: 25,
  Digit7: 26, Minus: 27, Digit8: 28, Digit0: 29, BracketRight: 30, KeyO: 31, KeyU: 32,
  BracketLeft: 33, KeyI: 34, KeyP: 35, Enter: 36, KeyL: 37, KeyJ: 38, Quote: 39, KeyK: 40,
  Semicolon: 41, Backslash: 42, Comma: 43, Slash: 44, KeyN: 45, KeyM: 46, Period: 47, Tab: 48,
  Space: 49, IntlBackslash: 50, Backspace: 51,
  F1: 122, F2: 120, F3: 99, F4: 118, F5: 96, F6: 97, F7: 98, F8: 100, F9: 101, F10: 109, F11: 103,
  F12: 111, PrintScreen: 105, ScrollLock: 107, Pause: 113, Insert: 114, Home: 115, PageUp: 116,
  Delete: 117, End: 119, PageDown: 121, ArrowLeft: 123, ArrowRight: 124, ArrowDown: 125, ArrowUp: 126,
  ContextMenu: 110,
};
const NAMED = {
  Backquote: "`", Equal: "=", Minus: "-", BracketRight: "]", BracketLeft: "[", Enter: "Enter",
  Quote: "'", Semicolon: ";", Backslash: "\\", Comma: ",", Slash: "/", Period: ".", Tab: "Tab",
  Space: "Пробел", IntlBackslash: "\\ (ISO)", Backspace: "Backspace", PrintScreen: "Print Screen",
  ScrollLock: "Scroll Lock", Pause: "Pause", Insert: "Insert", Home: "Home", PageUp: "Page Up",
  Delete: "Delete", End: "End", PageDown: "Page Down", ArrowLeft: "←", ArrowRight: "→",
  ArrowDown: "↓", ArrowUp: "↑", ContextMenu: "Меню",
};
const KEY_NAME = Object.fromEntries(
  Object.entries(KVK).map(([code, k]) => [k, NAMED[code] ?? code.replace(/^(Key|Digit)/, "")]),
);
// Core order and Windows names.
const MODS = [["ctrl", "Ctrl"], ["opt", "Alt"], ["shift", "Shift"], ["cmd", "Win"]];
const CORE_ORDER = ["cmd", "ctrl", "opt", "shift"];

function display(s) {
  if (!s) return "Не задано";
  if (s === "double:shift") return "Двойной Shift";
  const parts = s.split("+");
  const key = KEY_NAME[parts.pop()] ?? "?";
  return [...MODS.filter(([m]) => parts.includes(m)).map(([, n]) => n), key].join("+");
}

/** Hotkey string for a keydown, or an error message. */
function encode(e) {
  const k = KVK[e.code];
  if (k === undefined) return { error: "Эту клавишу нельзя назначить." };
  const held = { cmd: e.metaKey, ctrl: e.ctrlKey, opt: e.altKey, shift: e.shiftKey };
  const mods = CORE_ORDER.filter((m) => held[m]);
  // A typing key with no Ctrl, Alt or Win would fire while typing.
  const typing = k <= 51;
  if (!mods.length || (typing && !mods.some((m) => m !== "shift")))
    return { error: typing ? "Нужна клавиша Ctrl, Alt или Win; Shift можно добавить к ним." : "Добавьте Shift, Ctrl, Alt или Win." };
  return { value: [...mods, k].join("+") };
}

let recording = null;

function assign(key, value) {
  const other = value && ACTIONS.find(([k]) => k !== key && st.settings[k] === value);
  if (other) {
    $("hotkey-hint").textContent = `${display(value)} уже назначено действию «${other[1]}».`;
    return;
  }
  $("hotkey-hint").textContent = "";
  update({ [key]: value });
}

function renderHotkeys() {
  const s = st.settings;
  $("hotkeys").replaceChildren(
    ...ACTIONS.map(([key, title]) => {
      const rec = recording === key;
      const id = "hk-" + key;
      return h(
        "div",
        { class: "row" },
        h("label", { for: id }, title),
        h(
          "div",
          { class: "controls" },
          h(
            "button",
            {
              type: "button",
              id,
              class: rec ? "key recording" : "key",
              disabled: !s,
              "aria-pressed": rec,
              onclick: () => {
                recording = rec ? null : key;
                renderHotkeys();
                $(id).focus();
              },
              onkeydown: (e) => {
                if (recording !== key || ["Shift", "Control", "Alt", "Meta"].includes(e.key)) return;
                e.preventDefault();
                if (e.key === "Escape") {
                  recording = null;
                  renderHotkeys();
                  $(id).focus();
                  return;
                }
                const r = encode(e);
                if (r.error) {
                  $("hotkey-hint").textContent = r.error;
                  return;
                }
                recording = null;
                assign(key, r.value);
                $(id).focus();
              },
              onblur: () => {
                if (recording === key) {
                  recording = null;
                  renderHotkeys();
                }
              },
            },
            rec ? "Нажмите сочетание…" : display(s?.[key]),
          ),
          h("button", { type: "button", class: "ghost", disabled: !s, onclick: () => assign(key, "double:shift") }, "Двойной Shift"),
          h("button", { type: "button", class: "ghost", disabled: !s, onclick: () => assign(key, "") }, "Отключить"),
        ),
      );
    }),
  );
}

// Исключения

let words = [];

async function loadExceptions() {
  if (!st.settings) return;
  words = (await call("exceptions")) ?? words;
  renderExceptions();
}

function renderExceptions() {
  const q = $("exception-search").value.trim().toLowerCase();
  const shown = q ? words.filter((w) => w.toLowerCase().includes(q)) : words;
  $("exception-list").replaceChildren(
    ...(shown.length
      ? shown.map((w) =>
          h("li", {}, w, h("button", { type: "button", class: "ghost", "aria-label": `Удалить «${w}»`, onclick: () => removeException(w) }, "Удалить")),
        )
      : [h("li", { class: "empty" }, words.length ? "Ничего не найдено" : "Исключений нет")]),
  );
  $("exception-count").textContent = `Всего: ${words.length}`;
}

async function removeException(w) {
  await call("remove_exception", { word: w });
  loadExceptions();
}

$("exception-search").addEventListener("input", renderExceptions);
$("exception-add").addEventListener("submit", async (e) => {
  e.preventDefault();
  const word = $("exception-word").value.trim();
  if (!word) return;
  if ((await call("add_exception", { word })) !== undefined) $("exception-word").value = "";
  loadExceptions();
});

// Автозамена

async function loadAutoreplace() {
  if (!st.settings) return;
  const pairs = (await call("autoreplace")) ?? [];
  $("autoreplace-list").replaceChildren(
    ...(pairs.length
      ? pairs.map(([from, to]) =>
          h(
            "tr",
            {},
            h("td", {}, from),
            h("td", {}, to),
            h(
              "td",
              {},
              h(
                "button",
                {
                  type: "button",
                  class: "ghost",
                  "aria-label": `Удалить «${from}»`,
                  onclick: async () => {
                    await call("remove_autoreplace", { from });
                    loadAutoreplace();
                  },
                },
                "Удалить",
              ),
            ),
          ),
        )
      : [h("tr", {}, h("td", { colspan: 3, class: "empty" }, "Замен нет"))]),
  );
}

$("autoreplace-add").addEventListener("submit", async (e) => {
  e.preventDefault();
  const from = $("ar-from").value.trim();
  const to = $("ar-to").value;
  if (!from || !to) return;
  if ((await call("set_autoreplace", { from, to })) !== undefined) {
    $("ar-from").value = "";
    $("ar-to").value = "";
    $("ar-from").focus();
  }
  loadAutoreplace();
});

// Обучение

let learnedCount = 0;

async function loadLearned() {
  if (!st.settings) return;
  const items = (await call("learned")) ?? [];
  learnedCount = items.length;
  $("learned-list").replaceChildren(
    ...(items.length
      ? items.map(([word, lang, n]) =>
          h(
            "tr",
            {},
            h("td", {}, word),
            h("td", {}, lang.toUpperCase()),
            h("td", { class: "num" }, String(n)),
            h(
              "td",
              {},
              h(
                "button",
                {
                  type: "button",
                  class: "ghost",
                  "aria-label": `Забыть «${word}»`,
                  onclick: async () => {
                    await call("forget_learned", { word, lang });
                    loadLearned();
                  },
                },
                "Забыть",
              ),
            ),
          ),
        )
      : [h("tr", {}, h("td", { colspan: 4, class: "empty" }, "Пока ничего не выучено"))]),
  );
}

$("learn-text").addEventListener("click", async () => {
  const r = await call("learn_text");
  if (r) $("learn-report").textContent = `Из текста: слов ${r.wordsSeen}, выучено ${r.added}, пропущено ${r.skipped}.`;
  loadLearned();
});

$("learned-clear").addEventListener("click", async () => {
  const yes = await confirmDialog(
    "Очистить всё выученное?",
    `Будут удалены все выученные слова (${learnedCount}) и статистика отмен, по которой подстраивается чувствительность. Отменить это нельзя.`,
    "Очистить",
  );
  if (!yes) return;
  await call("clear_learned");
  loadLearned();
});

// Приложения

const DELAYS = [[null, "Общая"], [0, "Нет"], [2000, "2 мс"], [5000, "5 мс"], [10000, "10 мс"]];
const DEFAULT_PROFILE = { manual_only: false, early_switch: null, strict: false, key_delay_us: null };

function profile(id) {
  return { ...DEFAULT_PROFILE, ...st.settings.apps[id] };
}

function setProfile(id, change) {
  update({ apps: { ...st.settings.apps, [id]: { ...profile(id), ...change } } });
}

function selectInput(label, options, value, onchange, disabled) {
  return h(
    "select",
    { "aria-label": label, disabled, onchange },
    options.map(([v, text]) => h("option", { value: JSON.stringify(v), selected: v === value }, text)),
  );
}

function renderApps() {
  const s = st.settings;
  if (!s) return $("app-list").replaceChildren();
  const ids = [...new Set([...s.excluded_apps, ...Object.keys(s.apps)])].sort((a, b) => a.localeCompare(b));
  const val = (e) => JSON.parse(e.target.value);
  $("app-list").replaceChildren(
    ...(ids.length
      ? ids.map((id) => {
          const p = profile(id);
          const off = s.excluded_apps.includes(id);
          const mode = off ? "off" : p.manual_only ? "hotkey" : "auto";
          return h(
            "tr",
            {},
            h("td", {}, id),
            h("td", {}, selectInput(`Режим: ${id}`, [["auto", "Авто"], ["hotkey", "Только хоткей"], ["off", "Выключено"]], mode, (e) => {
              const m = val(e);
              update({
                excluded_apps: [...s.excluded_apps.filter((a) => a !== id), ...(m === "off" ? [id] : [])],
                apps: { ...s.apps, [id]: { ...p, manual_only: m === "hotkey" } },
              });
            })),
            h("td", {}, selectInput(`Раннее исправление: ${id}`, [[null, "Как везде"], [true, "Да"], [false, "Нет"]], p.early_switch, (e) => setProfile(id, { early_switch: val(e) }), off)),
            h("td", {}, h("input", { type: "checkbox", "aria-label": `Строгий режим: ${id}`, checked: p.strict, disabled: off, onchange: (e) => setProfile(id, { strict: e.target.checked }) })),
            h("td", {}, selectInput(`Задержка между нажатиями: ${id}`, DELAYS, p.key_delay_us, (e) => setProfile(id, { key_delay_us: val(e) }), off)),
            h(
              "td",
              {},
              h(
                "button",
                {
                  type: "button",
                  class: "ghost",
                  "aria-label": `Удалить ${id}`,
                  onclick: () => {
                    const apps = { ...s.apps };
                    delete apps[id];
                    update({ excluded_apps: s.excluded_apps.filter((a) => a !== id), apps });
                  },
                },
                "Удалить",
              ),
            ),
          );
        })
      : [h("tr", {}, h("td", { colspan: 6, class: "empty" }, "Все программы работают по общим настройкам"))]),
  );
}

function addApp(id) {
  id = id.trim().toLowerCase();
  if (!id || !st.settings || id in st.settings.apps || st.settings.excluded_apps.includes(id)) return;
  setProfile(id, {});
}

$("app-add").addEventListener("submit", (e) => {
  e.preventDefault();
  addApp($("app-name").value);
  $("app-name").value = "";
});
$("app-pick").addEventListener("click", async () => {
  const id = await call("pick_app");
  if (id) addApp(id);
});

// Импорт и экспорт

const LISTS = [
  ["exceptions", "Исключения", "TXT, UTF-8: одно слово на строку, строки с # пропускаются."],
  ["autoreplace", "Автозамена", "CSV: from,to"],
  ["learned", "Выученное", "CSV: word,lang,count"],
];

function report(title, r) {
  const errs = r.errors.slice(0, 20).map(([line, msg]) => h("li", {}, line ? `Строка ${line}: ${msg}` : `Отклонено: ${msg}`));
  if (r.errors.length > 20) errs.push(h("li", {}, `И ещё ${r.errors.length - 20}.`));
  $("io-report").replaceChildren(
    h("h2", {}, `Импорт: ${title}`),
    h("p", {}, `Добавлено: ${r.added}. Дубликаты: ${r.duplicates}. Ошибки: ${r.errors.length}.`),
    h("ul", { class: "plain" }, errs),
  );
}

async function importList(list, title, replace) {
  if (replace && !(await confirmDialog(`Заменить список «${title}»?`, "Текущий список будет полностью заменён содержимым выбранного файла. Отменить это нельзя.", "Выбрать файл")))
    return;
  const r = await call("import", { list, replace });
  if (r) report(title, r);
}

$("io").replaceChildren(
  ...LISTS.map(([list, title, format]) => [
    h("h2", {}, title),
    h("p", { class: "lead" }, format),
    h(
      "div",
      { class: "toolbar" },
      h("button", { type: "button", onclick: () => importList(list, title, false) }, "Добавить из файла…"),
      h("button", { type: "button", onclick: () => importList(list, title, true) }, "Заменить из файла…"),
      h(
        "button",
        {
          type: "button",
          onclick: async () => {
            const name = await call("export", { list });
            if (name) toast(`Сохранено: ${name}`, true);
          },
        },
        "Экспорт…",
      ),
    ),
  ]),
);

// State

function renderPrivacy() {
  $("privacy").textContent =
    "Бесплатная программа с открытым исходным кодом. " +
    (st.updater && st.check_updates
      ? "В сеть обращается только для проверки обновлений, это можно выключить в разделе «Основные». "
      : "В сеть не обращается. ") +
    "Нажатия клавиш не записываются и никуда не отправляются. Выученные слова хранятся только на этом компьютере.";
}

async function refresh() {
  const s = await call("status");
  if (!s) return;
  st = s;
  document.documentElement.classList.toggle("mica", s.mica);
  $("startup-error").hidden = !s.error;
  $("startup-error").textContent = s.error ? `Tab Switcher не запущен: ${s.error}` : "";
  $("autostart").checked = s.autostart;
  $("warning-list").replaceChildren(...s.warnings.map((w) => h("li", {}, w)));
  if (!s.warnings.length) $("warnings").hidden = true;
  $("version").textContent = s.version;
  renderPrivacy();
  for (const id of ["exception-word", "ar-from", "ar-to", "app-name"]) $(id).disabled = !s.settings;
  renderSettings();
}

(async () => {
  await refresh();
  if (st.warnings?.length) $("warnings").hidden = false;
  select(tabs[0], false);
  // The tray or a hotkey changed something (pause, a learned word).
  await listen("changed", async () => {
    if (recording) return;
    await refresh();
    const tab = tabs.find((t) => t.getAttribute("aria-selected") === "true");
    if (tab?.id === "t-learned") loadLearned();
  });
})();
