//! Helpers shared by the go_*.rs ports of the ondemand parser tests.
#![allow(dead_code)]

use std::time::Duration;

/// Lossy UTF-8 of a parser's byte name, for messages and comparisons.
pub fn s(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// The (type, name) list of a parser's raw symbols equals `want`, in order.
pub fn assert_syms<'a>(got: impl Iterator<Item = (&'a str, &'a [u8])>, want: &[(&str, &str)]) {
    let got: Vec<(String, String)> = got.map(|(t, n)| (t.to_string(), s(n))).collect();
    let want: Vec<(String, String)> = want.iter().map(|(t, n)| (t.to_string(), n.to_string())).collect();
    assert_eq!(got, want, "got {} symbols, want {}", got.len(), want.len());
}

/// Runs `f` on a thread with rnav's parser stack (extract::PARSE_STACK,
/// 256 MiB): the parsers recurse as deep as the input nests, as Go's do on
/// goroutine stacks that grow to 1 GiB; a test thread's 2 MiB is not the
/// stack the parsers run on in rnav.
pub fn on_parse_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// The time limit of a ported timed test: Go's limit in release builds,
/// 10 s in debug builds (unoptimised Rust is far slower than `go test`).
pub fn time_limit(go_limit: Duration) -> Duration {
    if cfg!(debug_assertions) {
        Duration::from_secs(10).max(go_limit)
    } else {
        go_limit
    }
}
