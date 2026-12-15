use super::*;
use crate::detect::LEARNED_K;
use crate::engine::{Action, Engine, KeyInput};
use crate::layout::KeyMap;
use crate::settings::Settings;
use Lang::*;

fn empty() -> Data {
    Data {
        settings: Settings::default(),
        exceptions: vec![],
        autoreplace: vec![],
        learned: vec![],
        app_prior: vec![],
        stats: vec![],
        warnings: vec![],
    }
}

fn user() -> UserData {
    UserData::from_data(&empty(), &[En, Ru])
}

fn out(u: &UserData) -> Data {
    let mut d = empty();
    u.write_into(&mut d);
    d
}

#[test]
fn undo_and_manual_add_half_k() {
    let mut u = user();
    u.undo("ghbdtn", En);
    assert_eq!(u.learned("ghbdtn", En), LEARNED_K / 2);
    u.undo("ghbdtn", En);
    assert_eq!(u.learned("ghbdtn", En), LEARNED_K);
    u.manual("привет", Ru);
    assert_eq!(u.learned("привет", Ru), LEARNED_K / 2);
    assert_eq!(u.learned("привет", En), 0);
}

#[test]
fn accepted_promotes_unknown_word_after_k() {
    let mut u = user();
    for _ in 0..LEARNED_K - 1 {
        u.accepted("ghbdtn", En, "app");
    }
    assert_eq!(u.learned("ghbdtn", En), 0);
    assert!(out(&u).learned.is_empty(), "pending is memory-only");
    u.accepted("ghbdtn", En, "app");
    assert_eq!(u.learned("ghbdtn", En), LEARNED_K);
    assert_eq!(out(&u).learned, [("ghbdtn".into(), En, LEARNED_K)]);
}

#[test]
fn accepted_dictionary_word_is_not_learned() {
    let mut u = user();
    for _ in 0..10 {
        u.accepted("hello", En, "app");
        u.accepted("привет", Ru, "app");
    }
    assert!(out(&u).learned.is_empty());
    assert!(u.pending.iter().all(|m| m.is_empty()));
}

#[test]
fn privacy_filter_blocks_persisting() {
    let mut u = user();
    let long = "a".repeat(25);
    for w in [
        "a",
        "ab1",
        "pass-word",
        "пароль",
        long.as_str(),
        "x y",
        "p@ss",
    ] {
        for _ in 0..LEARNED_K {
            u.accepted(w, En, "app");
        }
        u.undo(w, En);
        u.manual(w, En);
    }
    // Cyrillic letters are fine for RU, Latin ones are not.
    u.undo("ghbdtn", Ru);
    u.manual("п", Ru);
    assert!(out(&u).learned.is_empty());
    u.undo("ab", En);
    u.undo(&"a".repeat(24), En);
    assert_eq!(out(&u).learned.len(), 2);
}

#[test]
fn learning_off_is_noop() {
    let mut d = empty();
    d.settings.learning = false;
    let mut u = UserData::from_data(&d, &[En, Ru]);
    u.undo("ghbdtn", En);
    u.manual("ghbdtn", En);
    for _ in 0..LEARNED_K {
        u.accepted("ghbdtn", En, "app");
    }
    assert_eq!(u.learned("ghbdtn", En), 0);
    assert_eq!(u.app_prior("app", En), 0.5);
    assert!(!u.take_dirty());
    // Turning it on later works; turning it off drops pending progress.
    u.set_learning(true);
    u.undo("ghbdtn", En);
    assert_eq!(u.learned("ghbdtn", En), LEARNED_K / 2);
}

#[test]
fn app_prior_formula() {
    let mut u = user();
    assert_eq!(u.app_prior("a", En), 0.5);
    for _ in 0..3 {
        u.accepted("hello", En, "a");
    }
    u.accepted("привет", Ru, "a");
    assert_eq!(u.app_prior("a", En), 4.0 / 6.0);
    assert_eq!(u.app_prior("a", Ru), 2.0 / 6.0);
    assert_eq!(u.app_prior("b", Ru), 0.5);
}

#[test]
fn counts_saturate() {
    let mut d = empty();
    d.learned = vec![("ghbdtn".into(), En, u32::MAX - 1)];
    d.app_prior = vec![("a".into(), En, u32::MAX), ("a".into(), Ru, u32::MAX)];
    let mut u = UserData::from_data(&d, &[En, Ru]);
    u.undo("ghbdtn", En);
    assert_eq!(u.learned("ghbdtn", En), u32::MAX);
    u.accepted("hello", En, "a");
    assert_eq!(
        out(&u).app_prior,
        [("a".into(), En, u32::MAX), ("a".into(), Ru, u32::MAX)]
    );
    assert!((u.app_prior("a", En) - 0.5).abs() < 1e-6);
}

#[test]
fn learned_cap_evicts_lowest_count_then_largest_key() {
    let mut d = empty();
    d.learned = (0..LEARNED_CAP - 2)
        .map(|i| {
            let w: String = (0..4)
                .map(|k| (b'a' + (i / 26usize.pow(k) % 26) as u8) as char)
                .collect();
            (w, En, 5)
        })
        .chain([("aaa".into(), En, 1), ("zzz".into(), En, 1)])
        .collect();
    let mut u = UserData::from_data(&d, &[En, Ru]);
    u.manual("newword", En);
    let rows = u.learned_rows();
    assert_eq!(rows.len(), LEARNED_CAP);
    assert!(rows.iter().any(|r| r.0 == "newword"));
    assert!(rows.iter().any(|r| r.0 == "aaa"));
    assert!(!rows.iter().any(|r| r.0 == "zzz"));
}

#[test]
fn exceptions_crud_and_prefix() {
    let mut u = user();
    assert!(u.add_exception("  SSH ").is_ok());
    u.add_exception("kubectl").unwrap();
    assert!(u.add_exception("two words").is_err());
    assert!(u.add_exception("").is_err());
    assert_eq!(u.exceptions(), ["kubectl", "ssh"]);
    assert!(u.is_exception("ssh"));
    assert!(!u.is_exception("ss"));
    assert!(u.is_exception_prefix("ku"));
    assert!(u.is_exception_prefix("ssh"));
    assert!(!u.is_exception_prefix("sshh"));
    assert!(!u.is_exception_prefix("kz"));
    assert!(!u.is_exception_prefix("a"));
    u.add_exception("Кубернетес").unwrap();
    assert!(u.is_exception_prefix("кубер"));
    assert!(u.is_exception("кубернетес"));
    assert!(!u.is_exception_prefix("кубx"));
    u.remove_exception("SSH");
    assert!(!u.is_exception("ssh"));
    assert!(!u.is_exception_prefix("ss"));
}

#[test]
fn autoreplace_crud_and_case_insensitive_lookup() {
    let mut u = user();
    u.set_autoreplace("  BTW ", "by the way").unwrap();
    assert_eq!(u.autoreplace("BTW").as_deref(), Some("by the way"));
    assert_eq!(u.autoreplace("btw").as_deref(), Some("by the way"));
    assert_eq!(u.autoreplace("bt"), None);
    assert!(u.set_autoreplace("a b", "x").is_err());
    assert!(u.set_autoreplace("x", "  ").is_err());
    u.set_autoreplace("btw", "By The Way").unwrap();
    assert_eq!(u.autoreplace_pairs(), [("btw".into(), "By The Way".into())]);
    u.remove_autoreplace("BTW");
    assert_eq!(u.autoreplace("btw"), None);
}

#[test]
fn forget_and_clear_learned() {
    let mut u = user();
    u.undo("ghbdtn", En);
    u.undo("привет", Ru);
    u.accepted("qwxz", En, "a");
    u.forget_learned("GHBDTN", En);
    assert_eq!(u.learned("ghbdtn", En), 0);
    assert_eq!(u.learned("привет", Ru), LEARNED_K / 2);
    u.forget_learned("qwxz", En);
    for _ in 0..LEARNED_K - 1 {
        u.accepted("qwxz", En, "a");
    }
    assert_eq!(u.learned("qwxz", En), 0, "forget also resets pending");
    u.clear_learned();
    assert!(u.learned_rows().is_empty());
    for _ in 0..LEARNED_K {
        u.accepted("qwxz", En, "a");
    }
    assert_eq!(u.learned("qwxz", En), LEARNED_K, "pending was cleared too");
}

#[test]
fn every_mutation_sets_dirty() {
    let mut u = user();
    assert!(!u.take_dirty());
    type Op = Box<dyn Fn(&mut UserData)>;
    let ops: Vec<Op> = vec![
        Box::new(|u| u.add_exception("abc").unwrap()),
        Box::new(|u| u.remove_exception("abc")),
        Box::new(|u| u.set_autoreplace("a", "b").unwrap()),
        Box::new(|u| u.remove_autoreplace("a")),
        Box::new(|u| u.undo("ghbdtn", En)),
        Box::new(|u| u.manual("ghbdtn", En)),
        Box::new(|u| u.accepted("hello", En, "a")),
        Box::new(|u| u.forget_learned("ghbdtn", En)),
        Box::new(|u| {
            u.manual("ghbdtn", En);
            u.take_dirty();
            u.clear_learned();
        }),
    ];
    for op in ops {
        op(&mut u);
        assert!(u.take_dirty());
        assert!(!u.take_dirty());
    }
}

#[test]
fn from_data_write_into_round_trip() {
    let mut d = empty();
    d.exceptions = vec!["ssh".into(), "kubectl".into()];
    d.autoreplace = vec![("btw".into(), "By The Way".into())];
    d.learned = vec![("ghbdtn".into(), En, 4), ("привет".into(), Ru, 2)];
    d.app_prior = vec![("com.a".into(), En, 3), ("com.a".into(), Ru, 7)];
    d.warnings = vec!["keep me".into()];
    d.settings.sound = true;
    let u = UserData::from_data(&d, &[En, Ru]);
    let mut back = empty();
    back.settings.sound = false;
    back.warnings = vec!["other".into()];
    u.write_into(&mut back);
    assert_eq!(back.exceptions, ["kubectl", "ssh"]);
    assert_eq!(back.autoreplace, d.autoreplace);
    assert_eq!(
        back.learned,
        [("ghbdtn".into(), En, 4), ("привет".into(), Ru, 2)]
    );
    assert_eq!(back.app_prior, d.app_prior);
    assert!(!back.settings.sound, "settings untouched");
    assert_eq!(back.warnings, ["other"], "warnings untouched");
}

#[test]
fn from_data_reapplies_rules() {
    let mut d = empty();
    d.exceptions = vec!["Ssh".into(), "bad word".into()];
    d.learned = vec![
        ("GHBDTN".into(), En, 4),
        ("pass1".into(), En, 4),
        ("a".into(), En, 4),
        ("привет".into(), En, 4),
    ];
    let u = UserData::from_data(&d, &[En, Ru]);
    assert_eq!(u.exceptions(), ["ssh"]);
    assert_eq!(u.learned_rows(), [("ghbdtn".into(), En, 4)]);
}

#[test]
fn accepted_skips_pending_for_learned_word() {
    let mut u = user();
    u.undo("qwxz", En);
    u.accepted("qwxz", En, "a");
    assert!(u.pending[0].is_empty());
}

#[test]
fn learning_flag_comes_from_settings() {
    let mut d = empty();
    d.settings.learning = false;
    let mut u = UserData::from_data(&d, &[En, Ru]);
    u.undo("ghbdtn", En);
    assert_eq!(u.learned("ghbdtn", En), 0);
}

#[test]
fn engine_stops_switching_after_two_undos() {
    let km = KeyMap::us_russian();
    let mut e = Engine::new(
        KeyMap::us_russian(),
        Detector::embedded(Lang::ALL),
        Settings {
            early_switch: false,
            ..Settings::default()
        },
        Box::new(user()),
    );
    let mut layout = En;
    let typ = |e: &mut Engine, layout: &mut Lang, s: &str| {
        let mut last = Action::None;
        for c in s.chars() {
            let (keycode, shift) = match c {
                ' ' => (49, false),
                _ => km.key_for(En, c).unwrap(),
            };
            let k = KeyInput {
                keycode,
                shift,
                ..KeyInput::default()
            };
            last = e.on_key(k, *layout, "com.test");
            if let Action::Replace {
                switch_to: Some(l), ..
            } = last
            {
                *layout = l;
            }
        }
        last
    };
    for _ in 0..2 {
        let a = typ(&mut e, &mut layout, "ghbdtn ");
        assert!(matches!(
            a,
            Action::Replace {
                switch_to: Some(Ru),
                ..
            }
        ));
        let a = e.on_convert_last(layout);
        assert!(matches!(
            a,
            Action::Replace {
                switch_to: Some(En),
                ..
            }
        ));
        layout = En;
    }
    assert_eq!(typ(&mut e, &mut layout, "ghbdtn "), Action::None);
}

trait Import {
    fn import(&mut self, kind: io::Kind, text: &str, mode: io::Mode) -> io::Report;
}

impl Import for UserData {
    fn import(&mut self, kind: io::Kind, text: &str, mode: io::Mode) -> io::Report {
        let (p, mut r) = parse_import(kind, text);
        self.apply(p, mode, &mut r).unwrap();
        r
    }
}

#[test]
fn replace_with_no_valid_rows_changes_nothing() {
    use crate::io::{Kind, Mode};
    let mut u = user();
    u.add_exception("ssh").unwrap();
    u.set_autoreplace("btw", "by the way").unwrap();
    u.manual("hello", En);
    u.take_dirty();
    let before = out(&u);
    for (kind, text) in [
        (Kind::Exceptions, ""),
        // CSV imported as exceptions: every row has spaces.
        (Kind::Exceptions, "btw,by the way\nomg,oh my god\n"),
        // A real autoreplace / learned export (with header) imported as exceptions.
        (Kind::Exceptions, &u.export(Kind::Autoreplace)),
        (Kind::Exceptions, &u.export(Kind::Learned)),
        // Word list imported as autoreplace / learned.
        (Kind::Autoreplace, "ssh\ngit\n"),
        (Kind::Learned, "from,to\nbtw,by the way\n"),
        (Kind::Learned, "word,lang,count\nab1,en,1\n"),
    ] {
        let (p, mut r) = parse_import(kind, text);
        assert!(p.is_empty(), "{kind:?}: {p:?}");
        let e = u.apply(p, Mode::Replace, &mut r);
        assert!(e.is_err(), "{kind:?}");
    }
    assert_eq!(out(&u), before);
    assert!(!u.take_dirty());
    // Merge with nothing valid is harmless and allowed.
    let r = u.import(Kind::Exceptions, "", Mode::Merge);
    assert_eq!(r.added, 0);
    assert_eq!(out(&u), before);
}

#[test]
fn import_merge_replace_and_export_roundtrip() {
    use crate::io::{Kind, Mode};
    let mut u = user();
    u.add_exception("ssh").unwrap();
    u.take_dirty();
    let r = u.import(Kind::Exceptions, "SSH\ngit\nbad word\n", Mode::Merge);
    assert_eq!((r.added, r.duplicates, r.errors.len()), (1, 1, 1));
    assert_eq!(u.exceptions(), vec!["git".to_string(), "ssh".to_string()]);
    assert!(u.take_dirty());
    let r = u.import(Kind::Exceptions, "vim\n", Mode::Replace);
    assert_eq!(r.added, 1);
    assert_eq!(u.exceptions(), vec!["vim".to_string()]);

    u.set_autoreplace("a", "old").unwrap();
    let r = u.import(
        Kind::Autoreplace,
        "from,to\na,new\nb,\"x, y\"\n",
        Mode::Merge,
    );
    assert_eq!((r.added, r.duplicates), (1, 1));
    assert_eq!(u.autoreplace("a").as_deref(), Some("old"));

    // Privacy filter: digits and too-short words are rejected, case is normalized.
    let r = u.import(
        Kind::Learned,
        "word,lang,count\nHello,en,3\nпривет,ru,2\nab1,en,1\nx,en,1\n",
        Mode::Merge,
    );
    assert_eq!(r.added, 2);
    assert_eq!(r.errors.len(), 2, "{:?}", r.errors);
    assert_eq!(u.learned("hello", En), 3);
    assert_eq!(u.learned("привет", Ru), 2);

    for kind in [Kind::Exceptions, Kind::Autoreplace, Kind::Learned] {
        let text = u.export(kind);
        let mut v = user();
        let r = v.import(kind, &text, Mode::Replace);
        assert!(r.errors.is_empty(), "{kind:?}: {:?}", r.errors);
        assert_eq!(v.export(kind), text, "{kind:?}");
    }
}

/// `n` events of one kind for the pair EN -> RU.
fn events(u: &mut UserData, s: Stat, n: u32) {
    (0..n).for_each(|_| u.count(En, Ru, s));
}

fn stats(u: &UserData) -> io::PairStats {
    out(u)
        .stats
        .into_iter()
        .find(|r| (r.0, r.1) == (En, Ru))
        .unwrap()
        .2
}

#[test]
fn adaptive_shift_rises_on_undos_bounded() {
    let mut u = user();
    // A single undo changes nothing: too few switches.
    events(&mut u, Stat::Switch, 1);
    events(&mut u, Stat::Undo, 1);
    assert_eq!(u.margin_adj(En, Ru), 0.0);
    // 2 undos in 50 switches (4% > 2%): one step up, only for this direction.
    events(&mut u, Stat::Undo, 1);
    events(&mut u, Stat::Switch, 49);
    assert!((u.margin_adj(En, Ru) - ADAPT_STEP).abs() < 1e-6);
    assert_eq!(u.margin_adj(Ru, En), 0.0);
    // Undo after undo never goes past the bound.
    for _ in 0..20 {
        events(&mut u, Stat::Undo, 5);
        events(&mut u, Stat::Switch, 50);
    }
    // Decay steps back from the bound every DECAY_AT switches.
    let s = u.margin_adj(En, Ru);
    assert!(
        (ADAPT_MAX - ADAPT_STEP - 1e-6..=ADAPT_MAX).contains(&s),
        "{s}"
    );
}

#[test]
fn adaptive_shift_falls_on_misses_bounded() {
    let mut u = user();
    // 5 of 50 by hand (10%) is not over the bar; 10 of 50 is.
    events(&mut u, Stat::Switch, 45);
    events(&mut u, Stat::Manual, 5);
    assert_eq!(u.margin_adj(En, Ru), 0.0);
    events(&mut u, Stat::Switch, 40);
    events(&mut u, Stat::Manual, 10);
    assert!((u.margin_adj(En, Ru) + ADAPT_STEP).abs() < 1e-6);
    // An undo rate of 0.5% or more stops the fall.
    events(&mut u, Stat::Undo, 1);
    events(&mut u, Stat::Switch, 40);
    events(&mut u, Stat::Manual, 10);
    assert!((u.margin_adj(En, Ru) + ADAPT_STEP).abs() < 1e-6);
    for _ in 0..20 {
        events(&mut u, Stat::Manual, 50);
    }
    let s = u.margin_adj(En, Ru);
    assert!(
        (-ADAPT_MAX..=-ADAPT_MAX + ADAPT_STEP + 1e-6).contains(&s),
        "{s}"
    );
}

#[test]
fn adaptive_counts_decay_and_shift_steps_back() {
    let mut u = user();
    for _ in 0..8 {
        events(&mut u, Stat::Undo, 2);
        events(&mut u, Stat::Switch, 50);
    }
    let before = stats(&u);
    assert_eq!((before.switches, before.undos), (400, 16));
    events(&mut u, Stat::Switch, 1);
    let p = stats(&u);
    assert_eq!((p.switches, p.undos, p.manual), (200, 8, 0));
    assert!(
        (p.shift - (before.shift - ADAPT_STEP)).abs() < 1e-6,
        "{p:?}"
    );
}

#[test]
fn adaptive_off_without_learning_and_cleared_with_it() {
    let mut u = user();
    events(&mut u, Stat::Manual, 50);
    assert!(u.margin_adj(En, Ru) < 0.0);
    // Saved and loaded; an out-of-range shift from disk is clamped.
    let mut d = out(&u);
    assert_eq!(
        UserData::from_data(&d, &[En, Ru]).margin_adj(En, Ru),
        u.margin_adj(En, Ru)
    );
    d.stats[0].2.shift = -9.0;
    assert_eq!(
        UserData::from_data(&d, &[En, Ru]).margin_adj(En, Ru),
        -ADAPT_MAX
    );
    u.set_learning(false);
    assert_eq!(u.margin_adj(En, Ru), 0.0);
    events(&mut u, Stat::Manual, 50);
    u.set_learning(true);
    assert_eq!(stats(&u).manual, 50);
    u.take_dirty();
    u.clear_learned();
    assert!(u.take_dirty() && out(&u).stats.is_empty());
    assert_eq!(u.margin_adj(En, Ru), 0.0);
}

#[test]
fn learn_from_text_takes_repeated_unknown_words() {
    let d = Detector::embedded(Lang::ALL);
    let km = KeyMap::us_russian();
    let text = "Kubernetes и kubernetes; hello hello, ГЫГЫ гыгы! zzqx once. Привет-привет x x";
    // Wrong-layout words and pieces of URLs, emails, identifiers and base64, each twice.
    let probes = "ghbdtn руддщ https://github.com/getUserName getUserName github.com \
                  user@yandex.ru aGVsbG8gd29ybGQ= 42zxq42zxq ";
    let (words, mut r) = text_words(&format!("{text} {}", probes.repeat(2)), &km, &d);
    // `hello` is a dictionary word; `zzqx`, `once` occur once; `x` is too short; `привет-привет`
    // has a hyphen; `ghbdtn`/`руддщ` read `привет`/`hello` in the other layout.
    assert_eq!(words, [(s("kubernetes"), En), (s("гыгы"), Ru)]);
    assert_eq!((r.words_seen, r.skipped), (28, 14));
    let mut u = user();
    u.add_learned("гыгы", Ru, LEARNED_K);
    u.take_dirty();
    u.learn_words(words, &mut r);
    assert_eq!((r.added, r.skipped), (1, 15));
    assert!(u.take_dirty());
    assert_eq!(u.learned("kubernetes", En), LEARNED_K);
}

fn s(x: &str) -> String {
    x.to_string()
}
