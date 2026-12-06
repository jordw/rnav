//! Ports of internal/langspec/langspec_test.go and
//! internal/codeindex/ondemand/langs_drift_test.go. Rust has no langspec
//! registry: each table that Go derived from it is spelled out where it is
//! used (symstore's langForFile / ByPath, the parsers' dispatch). REGISTRY
//! below is Go's langspec.Registry copied; the tests pin every Rust table to
//! it, so a language added to one table and not the others fails here.
use crate::symstore::{file_scoped, lang_is, parseable, supported};

struct Capability {
    id: &'static str,
    display: &'static str,
    exts: &'static [&'static str],
    parse_symbols: bool,
    tier: &'static str,
}

const fn cap(id: &'static str, display: &'static str, exts: &'static [&'static str], tier: &'static str) -> Capability {
    Capability { id, display, exts, parse_symbols: true, tier }
}

/// langspec.Registry.
const REGISTRY: &[Capability] = &[
    cap("go", "Go", &[".go"], "primary"),
    cap("javascript", "JavaScript", &[".js", ".jsx", ".mjs", ".cjs"], "primary"),
    cap("typescript", "TypeScript", &[".ts", ".tsx", ".mts", ".cts"], "primary"),
    cap("python", "Python", &[".py", ".pyi"], "primary"),
    cap("java", "Java", &[".java"], "primary"),
    cap("rust", "Rust", &[".rs"], "primary"),
    cap("ruby", "Ruby", &[".rb"], "verified"),
    cap("c", "C", &[".c", ".h"], "verified"),
    cap("cpp", "C++", &[".cpp", ".cc", ".cxx", ".hpp", ".hxx", ".hh"], "verified"),
    cap("csharp", "C#", &[".cs"], "verified"),
    cap("kotlin", "Kotlin", &[".kt", ".kts"], "verified"),
    cap("swift", "Swift", &[".swift"], "verified"),
    cap("php", "PHP", &[".php"], "verified"),
    cap("lua", "Lua", &[".lua"], "verified"),
    cap("zig", "Zig", &[".zig"], "verified"),
    cap("scala", "Scala", &[".scala", ".sc"], "experimental"),
    cap("yaml", "YAML", &[".yml", ".yaml"], "experimental"),
    cap("erb", "ERB", &[".erb"], "experimental"),
];

/// Extensions no table may claim (langspec's deliberate exclusions, and
/// common non-source files).
const NOT_REGISTERED: &[&str] = &[
    ".phtml", ".c++", ".unk", ".md", ".txt", ".json", ".toml", ".sh", ".html", ".css", ".xml", ".m", ".mm", ".pl",
    ".hs", ".ex", ".dart", ".vue", ".svelte", ".lean", ".gradle", ".sql", ".proto", ".d", ".ts2", ".",
];

/// langspec.ByExt via the Rust tables: the language id whose ByPath
/// matches, if any.
fn by_path(path: &str) -> Option<&'static str> {
    REGISTRY.iter().find(|c| lang_is(path, c.id.as_bytes())).map(|c| c.id)
}

/// TestRegistry_StructuralSanity, on the copy.
#[test]
fn registry_structural_sanity() {
    let mut ids = std::collections::HashSet::new();
    let mut exts = std::collections::HashMap::new();
    for c in REGISTRY {
        assert!(!c.id.is_empty() && ids.insert(c.id), "empty or duplicate ID {:?}", c.id);
        assert!(!c.display.is_empty(), "{}: empty DisplayName", c.id);
        assert!(!c.exts.is_empty(), "{}: no extensions", c.id);
        for e in c.exts {
            assert!(e.starts_with('.') && e.to_lowercase() == *e, "{}: extension {e:?}", c.id);
            if let Some(prev) = exts.insert(*e, c.id) {
                panic!("extension {e:?} claimed by {prev:?} and {:?}", c.id);
            }
        }
        assert!(matches!(c.tier, "primary" | "verified" | "experimental"), "{}: unknown EvalTier {:?}", c.id, c.tier);
    }
}

/// TestByExt_Lookup and TestByPath.
#[test]
fn by_ext_and_by_path() {
    for (ext, want) in [
        (".go", Some("go")),
        (".tsx", Some("typescript")),
        (".cjs", Some("javascript")),
        (".pyi", Some("python")),
        (".kts", Some("kotlin")),
        (".sc", Some("scala")),
        (".CPP", Some("cpp")), // case-insensitive
        (".phtml", None),      // intentionally excluded
        (".c++", None),        // intentionally excluded
        (".unk", None),
    ] {
        assert_eq!(by_path(&format!("x{ext}")), want, "ByExt({ext:?})");
    }
    assert_eq!(by_path("/foo/bar/main.go"), Some("go"));
    assert_eq!(by_path("Foo.D.TS"), Some("typescript"), "filepath.Ext returns .TS");
    assert_eq!(by_path("Makefile"), None);
}

/// TestLangByExt_RegistryParity: ondemand's langByExt (Rust: symstore's
/// langForFile, behind parseable/supported/file_scoped and lang_is) has
/// exactly the registry's extensions, each under the registry's id and
/// display name.
#[test]
fn lang_by_ext_registry_parity() {
    for c in REGISTRY {
        for e in c.exts {
            for p in [format!("a{e}"), format!("dir/a{}", e.to_uppercase())] {
                assert!(parseable(&p), "{p}: registry has {} but symstore cannot parse it", c.id);
                assert!(lang_is(&p, c.id.as_bytes()), "{p}: not {}", c.id);
                assert!(lang_is(&p, c.display.to_lowercase().as_bytes()), "{p}: not {}", c.display);
                let fs = matches!(c.id, "yaml" | "erb");
                assert_eq!(file_scoped(&p), fs, "{p}: file_scoped");
                assert_eq!(supported(&p), !fs, "{p}: supported");
                let others: Vec<&str> =
                    REGISTRY.iter().filter(|o| o.id != c.id && lang_is(&p, o.id.as_bytes())).map(|o| o.id).collect();
                assert!(others.is_empty(), "{p}: also {others:?}");
            }
        }
    }
    for e in NOT_REGISTERED {
        let p = format!("a{e}");
        assert!(!parseable(&p), "{p}: parseable but not in the registry");
        assert_eq!(by_path(&p), None, "{p}");
    }
}

/// TestParse_RegistryParity: the parsers' dispatch registers exactly the
/// extensions whose language has ParseSymbols.
#[test]
fn parse_registry_parity() {
    use parsers::types::lang_for_path;
    for c in REGISTRY {
        for e in c.exts {
            let p = format!("a{e}");
            assert_eq!(lang_for_path(&p).is_some(), c.parse_symbols, "{p}: parsers dispatch vs ParseSymbols");
        }
    }
    for e in NOT_REGISTERED {
        assert!(lang_for_path(&format!("a{e}")).is_none(), "parsers dispatch has {e:?}, the registry does not");
    }
}
