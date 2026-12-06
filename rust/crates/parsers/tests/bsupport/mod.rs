//! Shared helpers for the ports of the Go parser tests (go_<lang>.rs, part B).
#![allow(dead_code)]

use parsers::types::RawSym;

pub fn s(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// Dump of a symbol list, for failure messages (Go's t.Logf listing).
pub fn dump(syms: &[RawSym]) -> String {
    let mut out = String::new();
    for (i, x) in syms.iter().enumerate() {
        out += &format!(
            "[{i}] {:<9} {:<20} L{}-{} parent={}\n",
            x.typ,
            s(&x.name),
            x.start_line,
            x.end_line,
            x.parent
        );
    }
    out
}

/// The strict ordered (type, name) assertion every Go fixture test makes.
pub fn assert_types_names(syms: &[RawSym], want: &[(&str, &str)]) {
    let got: Vec<(String, String)> = syms.iter().map(|x| (x.typ.to_string(), s(&x.name))).collect();
    let want: Vec<(String, String)> = want.iter().map(|(t, n)| (t.to_string(), n.to_string())).collect();
    assert_eq!(got, want, "symbols:\n{}", dump(syms));
}

/// (type, name, start line, parent) per symbol.
pub fn assert_tnlp(syms: &[RawSym], want: &[(&str, &str, i64, i64)]) {
    let got: Vec<(String, String, i64, i64)> = syms
        .iter()
        .map(|x| (x.typ.to_string(), s(&x.name), x.start_line, x.parent))
        .collect();
    let want: Vec<(String, String, i64, i64)> = want
        .iter()
        .map(|(t, n, l, p)| (t.to_string(), n.to_string(), *l, *p))
        .collect();
    assert_eq!(got, want, "symbols:\n{}", dump(syms));
}

/// No symbol is named any of `bad`.
pub fn assert_none_named(syms: &[RawSym], bad: &[&str]) {
    for x in syms {
        assert!(!bad.contains(&s(&x.name).as_str()), "spurious symbol {} {}\n{}", x.typ, s(&x.name), dump(syms));
    }
}

pub fn find<'a>(syms: &'a [RawSym], name: &str) -> Option<&'a RawSym> {
    syms.iter().find(|x| x.name == name.as_bytes())
}

/// name -> type, last one wins (Go's `names[s.Name] = s.Type` maps).
pub fn type_of(syms: &[RawSym], name: &str) -> String {
    syms.iter().rev().find(|x| x.name == name.as_bytes()).map(|x| x.typ.to_string()).unwrap_or_default()
}

pub fn paths<'a, I: IntoIterator<Item = &'a Vec<u8>>>(it: I) -> Vec<String> {
    it.into_iter().map(|p| s(p)).collect()
}
