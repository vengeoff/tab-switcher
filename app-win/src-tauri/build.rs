fn main() {
    // On macOS the crate is an empty binary (see main.rs): no Tauri context to generate.
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        tauri_build::build();
    }
}
