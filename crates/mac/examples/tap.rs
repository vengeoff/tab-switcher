//! Manual smoke test: runs the service in the foreground and prints its events.
//! `cargo run -p tabswitcher-mac --example tap [store dir]` (default: the app's data dir).
#[cfg(target_os = "macos")]
mod imp {

    use core_foundation::runloop::{CFRunLoop, kCFRunLoopDefaultMode};
    use std::path::PathBuf;
    use std::time::Duration;
    use tabswitcher::Service;
    use tabswitcher::permissions::{
        has_accessibility, has_input_monitoring, request_accessibility, request_input_monitoring,
    };
    use tabswitcher_core::store::Store;

    pub fn main() {
        println!(
            "accessibility: {}, input monitoring: {}",
            has_accessibility(),
            has_input_monitoring()
        );
        if !has_accessibility() {
            request_accessibility();
        }
        if !has_input_monitoring() {
            request_input_monitoring();
        }
        let dir = std::env::args()
            .nth(1)
            .map_or_else(Store::default_dir, PathBuf::from);
        let svc = match Service::start(dir.clone()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("start failed: {e}");
                std::process::exit(1);
            }
        };
        svc.set_listener(Box::new(|e| println!("{e:?}")));
        println!("running with {}; Ctrl-C to quit", dir.display());
        // Layout switches are dispatched to the main queue: keep the main run loop running.
        // TAP_SECS=n: run n seconds, then stop (prints the callback stats with `--features perf`).
        match std::env::var("TAP_SECS").ok().and_then(|s| s.parse().ok()) {
            Some(n) => {
                let _ = CFRunLoop::run_in_mode(
                    unsafe { kCFRunLoopDefaultMode },
                    Duration::from_secs(n),
                    false,
                );
                let _ = svc.stop();
            }
            None => CFRunLoop::run_current(),
        }
    }
}

fn main() {
    #[cfg(target_os = "macos")]
    imp::main();
    #[cfg(not(target_os = "macos"))]
    eprintln!("macOS only");
}
