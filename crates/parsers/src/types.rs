//! SymbolInfo and the handwritten_adapt.go adapters, plus Parse/ParseBytes
//! dispatch (langs.go) for the ported languages.

use crate::{cpp, rust, zig};
use crate::{csharp, php, swift};
use crate::{erb, ruby};
use crate::{go, python, ts};
use crate::{java, kotlin, scala};
use crate::{lua, yaml};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolInfo {
    pub typ: &'static str,
    pub name: Vec<u8>,
    pub start_line: u32,
    pub end_line: u32,
    pub start_byte: u32,
    pub end_byte: u32,
    pub parent_index: i64,
    pub receiver: Vec<u8>,
}

/// A parser's raw symbol, common shape for Python/TS (Go has receiver, no parent).
pub struct RawSym {
    pub typ: &'static str,
    pub name: Vec<u8>,
    pub start_line: i64,
    pub end_line: i64,
    pub parent: i64,
    pub receiver: Vec<u8>,
}

pub fn compute_line_offsets(src: &[u8]) -> Vec<u32> {
    let mut offsets = Vec::with_capacity(64);
    offsets.push(0u32);
    for (i, &b) in src.iter().enumerate() {
        if b == b'\n' {
            offsets.push((i + 1) as u32);
        }
    }
    offsets
}

fn line_start_byte(offsets: &[u32], line: i64) -> u32 {
    if line <= 0 || line > offsets.len() as i64 {
        return 0;
    }
    offsets[(line - 1) as usize]
}

fn line_end_byte(offsets: &[u32], line: i64, src_len: usize) -> u32 {
    if line <= 0 {
        return 0;
    }
    if line >= offsets.len() as i64 {
        return src_len as u32;
    }
    offsets[line as usize]
}

/// The *ToSymbolInfo adapters (all identical bar Go's ParentIndex = -1, which
/// the Go port encodes in RawSym.parent).
pub fn to_symbol_info(src: &[u8], syms: Vec<RawSym>) -> Vec<SymbolInfo> {
    if syms.is_empty() {
        return Vec::new();
    }
    let offsets = compute_line_offsets(src);
    syms.into_iter()
        .map(|s| SymbolInfo {
            typ: s.typ,
            name: s.name,
            start_line: s.start_line as u32,
            end_line: s.end_line as u32,
            start_byte: line_start_byte(&offsets, s.start_line),
            end_byte: line_end_byte(&offsets, s.end_line, src.len()),
            parent_index: s.parent,
            receiver: s.receiver,
        })
        .collect()
}

pub fn resolve_receivers(syms: &mut [SymbolInfo]) {
    for i in 0..syms.len() {
        let (pi, typ) = (syms[i].parent_index, syms[i].typ);
        if !syms[i].receiver.is_empty() || pi < 0 || pi >= syms.len() as i64 {
            continue;
        }
        if typ != "method" && typ != "function" {
            continue;
        }
        let parent = &syms[pi as usize];
        match parent.typ {
            "class" | "struct" | "interface" | "impl" | "trait" | "enum" | "module" => {
                let name = parent.name.clone();
                syms[i].receiver = name;
                if typ == "function" {
                    syms[i].typ = "method";
                }
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Go,
    Python,
    TS,
    TSX,
    Ruby,
    ERB,
    Java,
    Kotlin,
    Scala,
    Lua,
    Yaml,
    CSharp,
    Swift,
    Php,
    Cpp,
    Zig,
    Rust,
}

/// strings.ToLower(filepath.Ext(path)) as far as the (ASCII) extension keys
/// can tell: unicode.ToLower maps exactly two non-ASCII runes to ASCII, the
/// Kelvin sign to `k` and U+0130 to `i`, so `x.\u{212A}t` is Kotlin to Go.
/// Any other non-ASCII rune lowers to non-ASCII and matches no key (None).
fn go_lower_ext(ext: &str) -> Option<String> {
    ext.chars()
        .map(|c| match c {
            '\u{212A}' => Some('k'),
            '\u{0130}' => Some('i'),
            c if c.is_ascii() => Some(c.to_ascii_lowercase()),
            _ => None,
        })
        .collect()
}

pub fn lang_for_path(path: &str) -> Option<Lang> {
    let base = path.rsplit('/').next().unwrap_or(path);
    let ext = go_lower_ext(&base[base.rfind('.')?..])?;
    match ext.as_str() {
        ".go" => Some(Lang::Go),
        ".py" | ".pyi" => Some(Lang::Python),
        ".ts" | ".mts" | ".cts" => Some(Lang::TS),
        ".tsx" | ".js" | ".jsx" | ".mjs" | ".cjs" => Some(Lang::TSX),
        ".rb" => Some(Lang::Ruby),
        ".erb" => Some(Lang::ERB),
        ".java" => Some(Lang::Java),
        ".kt" | ".kts" => Some(Lang::Kotlin),
        ".scala" | ".sc" => Some(Lang::Scala),
        ".lua" => Some(Lang::Lua),
        ".yml" | ".yaml" => Some(Lang::Yaml),
        ".cs" => Some(Lang::CSharp),
        ".swift" => Some(Lang::Swift),
        ".php" => Some(Lang::Php),
        ".c" | ".h" | ".cc" | ".cpp" | ".cxx" | ".hpp" | ".hxx" | ".hh" => Some(Lang::Cpp),
        ".zig" => Some(Lang::Zig),
        ".rs" => Some(Lang::Rust),
        _ => None,
    }
}

/// safeParse: a panicking parser degrades to no symbols.
pub fn safe_parse(f: impl FnOnce() -> Vec<SymbolInfo> + std::panic::UnwindSafe) -> Vec<SymbolInfo> {
    std::panic::catch_unwind(f).unwrap_or_default()
}

/// Parse with recovery (`safe_parse` around `parse_lang_raw`).
pub fn parse_lang(lang: Lang, src: &[u8]) -> Vec<SymbolInfo> {
    safe_parse(|| parse_lang_raw(lang, src))
}

/// One language's parser, RAW: a panic propagates (the fuzz/robustness
/// tests call it so a panic fails them instead of being swallowed).
pub fn parse_lang_raw(lang: Lang, src: &[u8]) -> Vec<SymbolInfo> {
    match lang {
        Lang::Go => to_symbol_info(src, go::parse_go(src).symbols),
        Lang::Python => to_symbol_info(src, python::parse_python(src).symbols),
        Lang::TS => to_symbol_info(src, ts::parse_ts(src).symbols),
        Lang::TSX => to_symbol_info(src, ts::parse_tsx(src).symbols),
        Lang::Ruby => to_symbol_info(src, ruby_raw(ruby::parse_ruby(src))),
        Lang::ERB => to_symbol_info(src, erb_raw(erb::parse_erb(src))),
        Lang::Java => to_symbol_info(src, java::parse_java(src).symbols),
        Lang::Kotlin => to_symbol_info(src, kotlin::parse_kotlin(src).symbols),
        Lang::Scala => to_symbol_info(src, scala::parse_scala(src).symbols),
        Lang::Lua => to_symbol_info(src, lua::parse_lua(src).symbols),
        Lang::Yaml => to_symbol_info(src, yaml_raw(yaml::parse_yaml(src))),
        Lang::CSharp => to_symbol_info(src, csharp::parse_csharp(src).symbols),
        Lang::Swift => to_symbol_info(src, swift::parse_swift(src).symbols),
        Lang::Php => to_symbol_info(src, php::parse_php(src).symbols),
        Lang::Cpp => to_symbol_info(src, cpp::parse_cpp(src).symbols),
        Lang::Zig => to_symbol_info(src, zig::parse_zig(src).symbols),
        Lang::Rust => to_symbol_info(src, rust::parse_rust(src).symbols),
    }
}

/// yamlToSymbolInfo's lineSpanSymbol: ParentIndex -1, no receiver.
fn yaml_raw(syms: Vec<yaml::YamlSymbol>) -> Vec<RawSym> {
    syms.into_iter()
        .map(|s| RawSym {
            typ: s.typ,
            name: s.name,
            start_line: s.start_line,
            end_line: s.end_line,
            parent: -1,
            receiver: Vec::new(),
        })
        .collect()
}

/// Parse (langs.go): dispatch by extension.
pub fn parse(path: &str, src: &[u8]) -> Vec<SymbolInfo> {
    match lang_for_path(path) {
        Some(l) => parse_lang(l, src),
        None => Vec::new(),
    }
}

/// ParseBytes: Parse plus receiver resolution.
pub fn parse_bytes(path: &str, src: &[u8]) -> Vec<SymbolInfo> {
    let mut syms = parse(path, src);
    resolve_receivers(&mut syms);
    syms
}

/// rubyToSymbolInfo: "module" becomes "class".
fn ruby_raw(r: ruby::RubyResult) -> Vec<RawSym> {
    let f = |s: ruby::RubySymbol| RawSym {
        typ: if s.typ == "module" { "class" } else { s.typ },
        name: s.name,
        start_line: s.start_line,
        end_line: s.end_line,
        parent: s.parent,
        receiver: Vec::new(),
    };
    r.symbols.into_iter().map(f).collect()
}

/// erbToSymbolInfo (lineSpanSymbol): no parent.
fn erb_raw(syms: Vec<erb::ERBSymbol>) -> Vec<RawSym> {
    let f = |s: erb::ERBSymbol| RawSym {
        typ: s.typ,
        name: s.name,
        start_line: s.start_line,
        end_line: s.end_line,
        parent: -1,
        receiver: Vec::new(),
    };
    syms.into_iter().map(f).collect()
}
