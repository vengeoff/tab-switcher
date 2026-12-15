//! Prints installed keyboard layouts as `crates/core/src/layout.rs` fixture tables (UCKeyTranslate).
//! `cargo run -p tabswitcher-mac --example dump_layouts [TIS ids...]` (default: the shipped fixtures).
#[cfg(target_os = "macos")]
fn main() {
    use tabswitcher::Source;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ids = if args.is_empty() {
        [
            "Ukrainian-PC",
            "Byelorussian",
            "Kazakh",
            "German",
            "PolishPro",
        ]
        .map(|n| format!("com.apple.keylayout.{n}"))
        .to_vec()
    } else {
        args
    };
    let esc = |c: char| match c {
        '\'' | '\\' => format!("'\\{c}'"),
        c => format!("'{c}'"),
    };
    for id in ids {
        let Some(src) = Source::installed(&id) else {
            eprintln!("{id}: not installed");
            continue;
        };
        for opt in [false, true] {
            let level = if opt { " Option level" } else { "" };
            println!("// {id}{level}: dumped via UCKeyTranslate (ISO keyboard type).");
            match src.rows(opt) {
                Ok(rows) => {
                    for (k, lo, hi) in rows {
                        println!("    ({k}, {}, {}),", esc(lo), esc(hi));
                    }
                }
                Err(e) => eprintln!("{e}"),
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}
