# Performance

Machine: Apple M1 Pro, macOS 26.7.3 (25G342). Release builds, measured 2026-12-08.

## Results vs. targets

| Metric | Target | Measured | Verdict |
|---|---|---|---|
| Callback logic p99 (2 004 keys, in-process, no OS) | <= 1 ms | p50 0.2 us, p99 4.5-5.0 us, max 10-15 us | pass |
| Callback p99 with the real tap (`perf` feature) | <= 1 ms | to be filled by a human run | open |
| Service idle CPU (60 s, `examples/tap`) | ~0% | 0.0% avg and max, 0.00 s CPU time over 60 s | pass |
| Service idle RSS (`ps`) | <= 25 MB | 31.2 MB | see notes |
| Service idle `phys_footprint` | - | 5.7 MB (peak 7.3 MB) | - |
| App idle CPU (onboarding state, window closed, 60 s) | ~0% | 0.0% avg and max, 0.00 s CPU time over 60 s | pass |
| App idle RSS (`ps`) | <= 25 MB | 86.8 MB | exceeds |
| App idle `phys_footprint` | - | 22 MB | - |
| Realistic total (app UI + running service) | <= 25 MB | RSS about 107 MB, footprint about 28 MB (estimate, see below) | exceeds |

## What the numbers mean

RSS from `ps` counts every resident page mapped into the process, including clean pages of the dyld shared cache (AppKit, SwiftUI, Carbon, ...) that are shared with every other app. `phys_footprint` (`footprint`, what Activity Monitor calls "Memory") counts only memory the process itself owns. Neither equals the "25 MB" in the plan unambiguously; both are reported.

Baselines measured on the same machine:

| Process | RSS | footprint |
|---|---|---|
| Swift: AppKit + Carbon loaded, `NSWorkspace.frontmostApplication`, idle run loop | 10.6 MB | 2.5 MB |
| Same + `TISCreateInputSourceList` (enabled layouts) | 18.9 MB | - |
| Minimal SwiftUI `MenuBarExtra` app (one `Text`) | 73.7 MB | 14 MB |
| Tab Switcher app, onboarding, window closed | 86.8 MB | 22 MB |
| `examples/tap` service (Rust core + tap) | 31.2 MB | 5.7 MB |

- The SwiftUI shell alone is about 74 MB RSS / 14 MB footprint. The app adds about 13 MB RSS / 8 MB footprint on top (Rust static library, models, views). The 25 MB RSS target cannot be met by any SwiftUI app; this is a decision for the controller (re-define the target as `phys_footprint`, or move the menu-bar shell to AppKit).
- The app cannot start the core without Accessibility / Input Monitoring, so the service was measured separately. The service's own cost on top of what the app already loads: footprint +5.7 MB, RSS about +20 MB (of which the TIS input-source enumeration is about 9 MB of shared framework pages, the 3.3 MB embedded dictionaries are clean file-backed pages, the rest is the Rust binary and CoreGraphics). Estimate for a running app: RSS about 87 + 20 = 107 MB, footprint about 22 + 6 = 28 MB.
- Idle CPU is zero in both: no timers or polling except the 5-minute saver wake-up of the service.

## Investigated, no fix

`Detector::embedded()` is built three times at start (the engine, `UserData` and the session copy for convert-selection; at the time of the measurement each also scanned every dictionary value for rank thresholds, which Task 19 removed). Hypothesis: that doubles memory. Measured: caching one detector in a `OnceLock` and cloning it (clones only copy slice references) changed RSS by 0 (31.28 MB vs 31.31 MB), and skipping the scan entirely still left +5 MB for the detector step, so the cost is the paging of the embedded fst data itself (3.3 MB clean, file-backed), not duplicate instances. The change was reverted.

## Reproduce

Callback logic, no OS and no events posted:

    cargo test --release -p tabswitcher-core bench -- --ignored --nocapture

Prints keys / replacements / p50 / p99 / max for 2 004 keystrokes of mixed RU/EN text typed in the right layout (half) and the wrong one (half), including `Engine::on_key` and `inject::plan` for each replacement (`crates/core/src/session.rs`, module `bench`; it drives `Session` like the macOS tap does). The test fails if p99 >= 1 ms. It excludes OS overhead (event delivery, `frontmostApplication`, `IsSecureEventInputEnabled`, event posting). Since Task 19 the same keystrokes are typed once untimed first: the models are no longer scanned at start, so their pages fault in on first use, a one-time cost that is not callback logic (cold first pass: p99 about 6.5 us).

Real tap callback durations (needs a human typing, no synthetic events are posted by tooling):

    TAP_SECS=60 cargo run --release -p tabswitcher-mac --features perf --example tap

Type for 60 s; on exit it prints `tap callback: N calls, last <=1024 samples: p50 / p99 / max` to stderr. Without `TAP_SECS` the example runs until Ctrl-C (which does not print). Typing includes the slow path (layout switch with replacement).

Idle RSS / CPU of the service:

    cargo build --release -p tabswitcher-mac --example tap
    ./target/release/examples/tap /tmp/store &
    ps -o rss=,%cpu= -p $!         # sample every second for 60 s
    footprint -p $!

Idle app: build Release (`cd app && xcodegen generate && xcodebuild ... -configuration Release build`), `open` the .app, close the onboarding window (System Events: `click button 1 of window 1` of the process), then the same `ps` / `footprint` commands against its pid.

## Caveats

- One machine, one run of each 60 s sample; RSS moves by a few hundred KB between runs.
- Idle service measured with Accessibility and Input Monitoring granted to the terminal and an empty store.
- With learning data loaded (up to `LEARNED_CAP` words) the service heap grows slightly; not measured.
- The in-process benchmark has a warm cache and no contention; the real callback also pays for OS calls and can be slower. Run the `perf` measurement before claiming the 1 ms target for the real tap.

## Decision (2026-12-08)

The memory target is redefined as `phys_footprint` ≤ 30 MB for the app with the core running (what Activity Monitor shows as "Memory"). The current estimate is about 28 MB, which meets it. `ps` RSS is not used as a target, because it counts shared system framework pages.
