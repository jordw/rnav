//! Ports of internal/codeindex/ondemand exactcase_test.go,
//! getsymbol_test.go and indexer_test.go's TestShouldIgnoreClaudeWorktrees,
//! on `symstore::Store` (Go's OnDemand). A child of symstore.rs, for
//! `prefer_exact_case`.
use super::{prefer_exact_case, Store, SymbolInfo};
use crate::gotests_tmp::TempDir;

fn sym(name: &str, file: &str) -> SymbolInfo {
    SymbolInfo {
        typ: "function",
        name: name.as_bytes().to_vec(),
        file: file.to_string(),
        start_line: 1,
        end_line: 1,
        start_byte: 0,
        end_byte: 1,
        receiver: Vec::new(),
    }
}

fn store(root: &TempDir, rnav_dir: &std::path::Path) -> Store {
    Store::new(crate::gopath::path_string(root.path()), rnav_dir.to_path_buf())
}

/// TestPreferExactCase.
#[test]
fn prefer_exact_case_wins_alone() {
    let cands = vec![sym("fileHash", "a"), sym("FileHash", "b"), sym("filehash", "c")];
    let got = prefer_exact_case(b"FileHash", cands.clone());
    assert!(got.len() == 1 && got[0].file == "b", "exact spelling should win alone, got {got:?}");
    let got = prefer_exact_case(b"FILEHASH", cands);
    assert_eq!(got.len(), 3, "no exact spelling: keep every case-insensitive candidate");
}

/// TestGetSymbol_SkipsOverloadDeclarations: TypeScript overload
/// declarations (no body) never win over the implementation.
#[test]
fn get_symbol_skips_overload_declarations() {
    let dir = TempDir::new("getsym");
    let src = "
/**
 * Disposes of the value(s) passed in.
 */
export function dispose<T>(d: T): T;
export function dispose<T>(d: T | undefined): T | undefined;
export function dispose<T>(arg: T | undefined): any {
\tif (arg) {
\t\t(arg as any).dispose();
\t}
\treturn arg;
}
";
    dir.write("lifecycle.ts", src.as_bytes());
    let s = store(&dir, &dir.path().join("no-index"));
    let sym = s.get_symbol("lifecycle.ts", b"dispose").unwrap_or_else(|_| panic!("get_symbol failed"));
    assert!(
        sym.end_line >= sym.start_line && sym.end_byte > sym.start_byte,
        "picked malformed symbol: lines={}-{} bytes={}-{}",
        sym.start_line,
        sym.end_line,
        sym.start_byte,
        sym.end_byte
    );
    assert_ne!(sym.end_line, sym.start_line, "picked a single-line decl, expected the multi-line impl");
}

/// TestShouldIgnoreClaudeWorktrees: files under .claude/worktrees are not
/// in the store, with no index (Go's RepoMap parse of every file) and with
/// one.
#[test]
fn claude_worktrees_are_not_indexed() {
    let tmp = TempDir::new("worktrees");
    tmp.write("main.go", b"package main\nfunc Hello() {}\n");
    tmp.write(".claude/worktrees/agent-abc123/main.go", b"package main\nfunc HelloDuplicate() {}\n");
    let names = |s: &Store| -> Vec<String> {
        let mut v: Vec<String> =
            s.all_symbols().iter().map(|s| String::from_utf8_lossy(&s.name).into_owned()).collect();
        v.sort();
        v
    };
    let none = TempDir::new("worktrees-idx");
    assert_eq!(names(&store(&tmp, &none.path().join("absent"))), ["Hello"]);

    let idx = TempDir::new("worktrees-idx");
    let built = crate::index::build_full_from_walk(tmp.path(), idx.path(), Some(crate::extract::index_extract));
    assert!(matches!(built, Ok(true)), "index build failed");
    assert_eq!(names(&store(&tmp, idx.path())), ["Hello"]);
}
