//! The index's symbol extractor: Go's `indexExtractor` (internal/dispatch)
//! with `ondemand.Parse`'s `safeParse`, on the parsers crate.
//!
//! - YAML and ERB are file-scoped (`ondemand.FileScoped`): no index symbols.
//! - `Parse`, not `ParseBytes`: no receiver resolution, so a parser's
//!   "function" stays a function in the index, as in Go.
//! - The kind byte is `store.ParseKind(type)`: unknown types are functions.
//! - A parser panic yields no symbols for that one file (`safeParse`). The
//!   release profile unwinds (panic = "unwind") so `catch_unwind` works; the
//!   panic hook (`install_panic_hook`) keeps such a panic silent unless
//!   RNAV_DEBUG is set, and then prints Go's line for it.
//! - Parsers recurse per nesting level (TS templates, Ruby and Kotlin
//!   interpolation, ...): Go's goroutine stacks grow to 1 GiB, a Rust thread's
//!   does not, so every extraction runs on a thread with a big stack
//!   (`PARSE_STACK`, `PATCH_STACK`; `index.rs` spawns them).
use std::cell::RefCell;
use std::sync::OnceLock;

/// Stack size of the full build's parser threads. Their files are at most
/// 1 MiB (the walk's cap), and the deepest nesting found in a 1 MiB file
/// (an unclosed TS template `` `${ `` repeated) needs about 43 MiB
/// (rust/SPIKE-writer.md, decision b): a 6x margin. The stack is reserved
/// address space; pages are committed only as recursion reaches them.
pub const PARSE_STACK: usize = 256 << 20;

/// Stack size of the patch's parser thread: a modified file is re-read
/// whatever its size (Go's collectPatches has no cap), so this one gets Go's
/// own goroutine limit, 1 GiB. One thread, reserved like the above.
pub const PATCH_STACK: usize = 1 << 30;

/// store.SymbolEntry without its FileID (the build assigns it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sym {
    pub name: Vec<u8>,
    pub kind: u8,
    pub start_line: u32,
    pub end_line: u32,
    pub start_byte: u32,
    pub end_byte: u32,
}

/// store.ParseKind.
pub fn kind(t: &str) -> u8 {
    match t {
        "function" => 0,
        "method" => 1,
        "struct" => 2,
        "class" => 3,
        "interface" => 4,
        "type" => 5,
        "variable" => 6,
        "constant" => 7,
        "enum" => 8,
        "impl" => 9,
        "field" => 10,
        "block" => 11,
        "declared" => 12,
        _ => 0,
    }
}

thread_local! {
    /// The file this thread is parsing, while it parses: the panic hook's
    /// sign that a panic is a parser's (caught per file) and not rnav's.
    static PARSING: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Test hook, never set in use: a path ending in this value panics inside the
/// extractor, as a parser bug would (scripts/rs-writer-test checks that the
/// release binary degrades it like Go's safeParse). Read once. The value is a
/// repo-relative slash path; `path` is absolute in OS separators.
fn injected_panic(path: &str) -> bool {
    static V: OnceLock<Option<String>> = OnceLock::new();
    V.get_or_init(|| {
        let v = std::env::var("RNAV_RS_TEST_PANIC").ok().filter(|v| !v.is_empty())?;
        Some(if cfg!(windows) { v.replace('\\', "/") } else { v })
    })
    .as_deref()
    // On Windows the path can mix separators (a root from Git Bash, a
    // repo-relative tail), so both sides are compared in slash form.
    .is_some_and(|v| if cfg!(windows) { path.replace('\\', "/").ends_with(v) } else { path.ends_with(v) })
}

/// indexExtractor(path, data): `path` is the absolute path (Go passes
/// `pi.abs`); only its extension matters.
pub fn index_extract(path: &str, data: &[u8]) -> Vec<Sym> {
    use parsers::types::{lang_for_path, parse_lang, Lang};
    let Some(lang) = lang_for_path(path) else { return Vec::new() };
    if matches!(lang, Lang::Yaml | Lang::ERB) {
        return Vec::new(); // YAML/ERB paths only mean something inside their file
    }
    PARSING.with(|p| *p.borrow_mut() = Some(path.to_string()));
    let r = std::panic::catch_unwind(|| {
        if injected_panic(path) {
            panic!("injected parser panic (RNAV_RS_TEST_PANIC)");
        }
        parse_lang(lang, data)
    });
    PARSING.with(|p| *p.borrow_mut() = None);
    let Ok(syms) = r else { return Vec::new() };
    syms.into_iter()
        .map(|s| Sym {
            name: s.name,
            kind: kind(s.typ),
            start_line: s.start_line,
            end_line: s.end_line,
            start_byte: s.start_byte,
            end_byte: s.end_byte,
        })
        .collect()
}

/// ondemand.Parse + resolveReceivers (parseFile) for `orient`/`focus`: every
/// parseable language, YAML and ERB included, a panic degraded to no
/// symbols as in Go's safeParse. Call it on a big-stack thread
/// (`PATCH_STACK`). `path` is the absolute path, as Go passes it.
pub fn parse_symbols(path: &str, data: &[u8]) -> Vec<parsers::SymbolInfo> {
    parsing(path, || std::panic::catch_unwind(|| parsers::parse_bytes(path, data)).unwrap_or_default())
}

/// Runs `f` (a parse of `path`, which catches its own panics) marked as
/// parsing `path`, so the panic hook treats a parser panic as Go's
/// `safeParse` does (ondemand.Parse, as `files` reaches it).
pub fn parsing<T>(path: &str, f: impl FnOnce() -> T) -> T {
    PARSING.with(|p| *p.borrow_mut() = Some(path.to_string()));
    let r = f();
    PARSING.with(|p| *p.borrow_mut() = None);
    r
}

/// A panic while a parser runs is caught per file (above): print nothing,
/// or with RNAV_DEBUG Go's `rnav: parser panic on <path>: <value>`. Any
/// other panic goes to the default hook.
pub fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let path = PARSING.try_with(|p| p.borrow().clone()).ok().flatten();
        let Some(path) = path else { return default(info) };
        if std::env::var_os("RNAV_DEBUG").is_some_and(|v| !v.is_empty()) {
            let p = info.payload();
            let msg = p
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_default();
            // `path` is bstr-encoded: Go prints its bytes.
            let mut line = b"rnav: parser panic on ".to_vec();
            crate::bstr::put(&mut line, &path);
            line.extend_from_slice(format!(": {msg}\n").as_bytes());
            let _ = std::io::Write::write_all(&mut std::io::stderr(), &line);
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// kind() is store.ParseKind: every kind Go names, in Go's numbering.
    #[test]
    fn kinds_match_go() {
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let fmt = std::fs::read_to_string(here.join("../../../internal/codeindex/store/format.go")).unwrap();
        let mut n = 0;
        for line in fmt.lines() {
            let l = line.trim();
            if let Some(rest) = l.strip_prefix("Kind") {
                // KindFunction  SymbolKind = 0
                let Some((name, num)) = rest.split_once("SymbolKind =") else { continue };
                let num: u8 = num.split_whitespace().next().unwrap().parse().unwrap();
                let t = name.trim().to_lowercase();
                assert_eq!(kind(&t), num, "{t}");
                n += 1;
            }
        }
        assert_eq!(n, 13);
        assert_eq!(kind("module"), 0);
        assert_eq!(kind("trait"), 0);
    }

    #[test]
    fn file_scoped_and_panics() {
        assert!(index_extract("/r/a.yml", b"a:\n  b: 1\n").is_empty());
        assert!(index_extract("/r/a.erb", b"<% content_for :x do %>\n<% end %>\n").is_empty());
        assert_eq!(index_extract("/r/a.go", b"package a\nfunc F() {}\n")[0].name, b"F");
        assert_eq!(index_extract("/r/a.\u{212A}t", b"fun f() {}\n")[0].name, b"f");
    }
}
