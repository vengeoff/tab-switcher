//! Prints every installed keyboard layout as a core `KeyMap` fixture table:
//! `cargo run -p tabswitcher-win --example dump_layouts_win`.

#[cfg(windows)]
fn main() {
    use tabswitcher_win::layouts;
    for hkl in layouts::installed() {
        let id = layouts::hex(hkl);
        println!("// HKL {id}: dumped via ToUnicodeEx. Rows: (keycode, unshifted, shifted).");
        println!("const L_{}: &[(u16, char, char)] = &[", id.to_uppercase());
        for (k, lo, hi) in layouts::rows(hkl) {
            println!("    ({k}, {lo:?}, {hi:?}),");
        }
        println!("];\n");
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("dump_layouts_win runs on Windows only");
}
