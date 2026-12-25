//! The comment/string classifier.
//!
//! One pass over a file's bytes yields its comment and string byte ranges, in
//! source order (sorted, disjoint). Everything outside them is code. The
//! grammar per language is a [`Lang`] table, picked by file name
//! ([`lang_for_base`]). This is the module `refs`, and later rename/drop
//! ballots and replace, call.
//!
//! **Stack.** The scan recurses as deep as the input nests (a JS template's
//! `${…}` inside a template, Python f-string fields). Callers must run the
//! scan on a thread with a big stack (the rnav binary's 1 GiB parser
//! threads, or the dump tool's), or a pathological input aborts the process.

/// An occurrence's lexical context (the numbering is part of the output).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    Code = 0,
    Comment = 1,
    String = 2,
}

impl Class {
    /// Class.String().
    pub fn as_str(self) -> &'static str {
        match self {
            Class::Comment => "comment",
            Class::String => "string",
            Class::Code => "code",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hash {
    None,
    Always,
    Word,
    Php,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sq {
    String,
    Raw,
    Char,
    Rust,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bt {
    None,
    Raw,
    Template,
    String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Heredoc {
    None,
    Sh,
    Ruby,
    Php,
}

/// One language's comment and string grammar.
pub struct Lang {
    pub name: &'static str,
    /// A real language table, not the fallback guess: unclosed ranges are
    /// suspect only in a known language.
    pub known: bool,
    line: &'static [&'static [u8]],
    hash: Hash,
    block: bool,
    nest_block: bool,
    sq: Sq,
    bt: Bt,
    multiline: bool,
    triple: bool,
    triple_esc: bool,
    python: bool,
    rust_raw: bool,
    swift_raw: bool,
    csharp: bool,
    cpp_raw: bool,
    lua_long: bool,
    ruby_block: bool,
    zig: bool,
    heredoc: Heredoc,
    yaml: bool,
    regex: bool,
    jsx_prose: bool,
}

const SLASH: &[&[u8]] = &[b"//"];

const BASE: Lang = Lang {
    name: "",
    known: true,
    line: &[],
    hash: Hash::None,
    block: false,
    nest_block: false,
    sq: Sq::String,
    bt: Bt::None,
    multiline: false,
    triple: false,
    triple_esc: false,
    python: false,
    rust_raw: false,
    swift_raw: false,
    csharp: false,
    cpp_raw: false,
    lua_long: false,
    ruby_block: false,
    zig: false,
    heredoc: Heredoc::None,
    yaml: false,
    regex: false,
    jsx_prose: false,
};

pub static GO: Lang = Lang { name: "go", line: SLASH, block: true, sq: Sq::Char, bt: Bt::Raw, ..BASE };
pub static C: Lang = Lang { name: "c", line: SLASH, block: true, sq: Sq::Char, ..BASE };
pub static CPP: Lang = Lang { name: "cpp", line: SLASH, block: true, sq: Sq::Char, cpp_raw: true, ..BASE };
pub static JAVA: Lang =
    Lang { name: "java", line: SLASH, block: true, sq: Sq::Char, triple: true, triple_esc: true, ..BASE };
pub static CS: Lang = Lang { name: "csharp", line: SLASH, block: true, sq: Sq::Char, csharp: true, ..BASE };
pub static KOTLIN: Lang =
    Lang { name: "kotlin", line: SLASH, block: true, nest_block: true, sq: Sq::Char, triple: true, ..BASE };
pub static SWIFT: Lang = Lang {
    name: "swift",
    line: SLASH,
    block: true,
    nest_block: true,
    sq: Sq::Char,
    triple: true,
    triple_esc: true,
    swift_raw: true,
    ..BASE
};
pub static SCALA: Lang =
    Lang { name: "scala", line: SLASH, block: true, nest_block: true, sq: Sq::Rust, triple: true, ..BASE };
pub static RUST: Lang = Lang {
    name: "rust",
    line: SLASH,
    block: true,
    nest_block: true,
    sq: Sq::Rust,
    multiline: true,
    rust_raw: true,
    ..BASE
};
pub static JS: Lang = Lang {
    name: "js",
    line: SLASH,
    block: true,
    sq: Sq::String,
    bt: Bt::Template,
    regex: true,
    jsx_prose: true,
    ..BASE
};
pub static PHP: Lang = Lang {
    name: "php",
    line: SLASH,
    hash: Hash::Php,
    block: true,
    sq: Sq::String,
    bt: Bt::String,
    multiline: true,
    heredoc: Heredoc::Php,
    ..BASE
};
pub static ZIG: Lang = Lang { name: "zig", line: SLASH, sq: Sq::Char, zig: true, ..BASE };
pub static PYTHON: Lang =
    Lang { name: "python", hash: Hash::Always, sq: Sq::String, triple: true, triple_esc: true, python: true, ..BASE };
pub static RUBY: Lang = Lang {
    name: "ruby",
    hash: Hash::Always,
    sq: Sq::String,
    bt: Bt::String,
    multiline: true,
    ruby_block: true,
    heredoc: Heredoc::Ruby,
    ..BASE
};
pub static SHELL: Lang = Lang {
    name: "shell",
    hash: Hash::Word,
    sq: Sq::Raw,
    bt: Bt::String,
    multiline: true,
    heredoc: Heredoc::Sh,
    ..BASE
};
pub static LUA: Lang = Lang { name: "lua", line: &[b"--"], sq: Sq::String, lua_long: true, ..BASE };
pub static YAML: Lang = Lang { name: "yaml", hash: Hash::Word, sq: Sq::String, multiline: true, yaml: true, ..BASE };
/// The guess for an unknown extension: C-style comments and the three
/// common quotes. Not `known`: its unterminated strings are never suspect.
pub static GENERIC: Lang =
    Lang { name: "generic", known: false, line: SLASH, block: true, sq: Sq::String, bt: Bt::String, ..BASE };

fn lang_by_ext(ext: &[u8]) -> Option<&'static Lang> {
    Some(match ext {
        b".go" => &GO,
        b".c" | b".h" => &C,
        b".cpp" | b".cc" | b".cxx" | b".c++" | b".hpp" | b".hxx" | b".hh" | b".h++" => &CPP,
        b".java" => &JAVA,
        b".cs" => &CS,
        b".kt" | b".kts" => &KOTLIN,
        b".swift" => &SWIFT,
        b".scala" | b".sc" => &SCALA,
        b".rs" => &RUST,
        b".js" | b".jsx" | b".mjs" | b".cjs" | b".ts" | b".tsx" | b".mts" | b".cts" => &JS,
        b".php" => &PHP,
        b".zig" => &ZIG,
        b".py" | b".pyi" => &PYTHON,
        b".rb" | b".rake" | b".gemspec" => &RUBY,
        b".sh" | b".bash" | b".zsh" => &SHELL,
        b".lua" => &LUA,
        b".yml" | b".yaml" => &YAML,
        _ => return None,
    })
}

/// Go's `strings.ToLower` as far as matching the ASCII extension table
/// needs: ASCII lowered, and the two non-ASCII runes Go lowers to ASCII
/// (U+0130 İ to `i`, U+212A Kelvin sign to `k`). Every other non-ASCII rune
/// (and invalid UTF-8) stays non-ASCII, so it can never match a key; it is
/// kept as a marker byte.
fn ext_lower(ext: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(ext.len());
    let mut i = 0;
    while i < ext.len() {
        let b = ext[i];
        if b < 0x80 {
            out.push(b.to_ascii_lowercase());
            i += 1;
            continue;
        }
        let (r, size) = decode_rune(&ext[i..]);
        match r {
            Some('\u{130}') => out.push(b'i'),
            Some('\u{212A}') => out.push(b'k'),
            _ => out.push(0x80),
        }
        i += size;
    }
    out
}

/// The table for a base name (Go's `filepath.Base` of the path; the caller
/// takes the base with its OS's rules): a few well-known basenames, else the
/// extension lowered, else the generic guess.
pub fn lang_for_base(base: &[u8]) -> &'static Lang {
    if base == b"Rakefile" || base == b"Gemfile" {
        return &RUBY;
    }
    if let Some(i) = base.iter().rposition(|&c| c == b'.') {
        if let Some(lg) = lang_by_ext(&ext_lower(&base[i..])) {
            return lg;
        }
    }
    &GENERIC
}

/// `filepath.Base` for Unix (`/`) or Windows (`\`, `/` and a volume name).
pub fn base(path: &[u8], windows: bool) -> &[u8] {
    if path.is_empty() {
        return b".";
    }
    let is_sep = |c: u8| c == b'/' || (windows && c == b'\\');
    let mut p = path;
    while p.len() > 1 && is_sep(p[p.len() - 1]) {
        p = &p[..p.len() - 1];
    }
    if windows {
        p = &p[windows_volume_len(p)..];
    }
    if let Some(i) = p.iter().rposition(|&c| is_sep(c)) {
        p = &p[i + 1..];
    }
    if p.is_empty() {
        return if windows { b"\\" } else { b"/" };
    }
    p
}

/// Length of a Windows volume name for Base: a drive letter or a UNC/device
/// prefix. The rnav binary uses pathrules.rs; this covers the dump tool.
fn windows_volume_len(p: &[u8]) -> usize {
    if p.len() >= 2 && p[1] == b':' && p[0].is_ascii_alphabetic() {
        return 2;
    }
    let sep = |c: u8| c == b'/' || c == b'\\';
    if p.len() >= 2 && sep(p[0]) && sep(p[1]) {
        // \\host\share
        let mut n = 2;
        while n < p.len() && !sep(p[n]) {
            n += 1;
        }
        if n < p.len() {
            n += 1;
            while n < p.len() && !sep(p[n]) {
                n += 1;
            }
        }
        return n;
    }
    0
}

/// The table for a path (its base by the build target's rules).
pub fn lang_for(path: &[u8]) -> &'static Lang {
    lang_for_base(base(path, cfg!(windows)))
}

/// A comment or string byte range [start, end). `open`: it never closed,
/// which in a known language usually means a misread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: usize,
    pub end: usize,
    pub class: Class,
    pub open: bool,
}

/// One scan of src: its comment and string ranges sorted
/// by start (and disjoint). See the module doc on stack depth.
pub fn classified_ranges(src: &[u8], lg: &Lang) -> Vec<Range> {
    classified_ranges_through(src, lg, usize::MAX)
}

/// classified_ranges, stopped once the top-level scan is past byte `last`:
/// every range that starts at or before `last` is the same as in the full
/// scan (the scan is left to right and a range is recorded whole, to its
/// close or EOF, before the scan moves on), so `class_of` agrees for every
/// offset ≤ `last`. Ranges after it are left out.
pub fn classified_ranges_through(src: &[u8], lg: &Lang, last: usize) -> Vec<Range> {
    let mut c = Classifier { src, lg, out: Vec::new(), pending: Vec::new(), last };
    c.code(0, false);
    c.out
}

/// The class at byte off (Code unless inside a range), and whether
/// that range never closed. Ranges must be sorted (classified_ranges).
pub fn class_of(off: usize, ranges: &[Range]) -> (Class, bool) {
    for r in ranges {
        if off >= r.start && off < r.end {
            return (r.class, r.open);
        }
        if r.start > off {
            break;
        }
    }
    (Class::Code, false)
}

struct Classifier<'a> {
    src: &'a [u8],
    lg: &'a Lang,
    out: Vec<Range>,
    pending: Vec<Vec<u8>>,
    /// Stop the top-level scan once past this offset (classified_ranges_through).
    last: usize,
}

pub fn is_ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// utf8.DecodeRune: (rune or None for RuneError on invalid input, size);
/// size 0 only for empty input.
pub fn decode_rune(b: &[u8]) -> (Option<char>, usize) {
    if b.is_empty() {
        return (None, 0);
    }
    let w = &b[..b.len().min(4)];
    let valid = match std::str::from_utf8(w) {
        Ok(s) => s,
        Err(e) => std::str::from_utf8(&w[..e.valid_up_to()]).unwrap_or(""),
    };
    match valid.chars().next() {
        Some(ch) => (Some(ch), ch.len_utf8()),
        None => (None, 1),
    }
}

#[inline]
fn hp(src: &[u8], i: usize, p: &[u8]) -> bool {
    i + p.len() <= src.len() && &src[i..i + p.len()] == p
}

/// Index of the newline ending the line holding i, or EOF.
fn line_end(src: &[u8], i: usize) -> usize {
    match src[i..].iter().position(|&c| c == b'\n') {
        Some(k) => i + k,
        None => src.len(),
    }
}

/// Index past the first closer at or after j, or EOF.
fn scan_until(src: &[u8], j: usize, closer: &[u8]) -> (usize, bool) {
    if j > src.len() {
        return (src.len(), false);
    }
    match find(&src[j..], closer) {
        Some(k) => (j + k + closer.len(), true),
        None => (src.len(), false),
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    memchr::memmem::find(hay, needle)
}

fn lua_long_open(src: &[u8], i: usize) -> (usize, bool) {
    if i >= src.len() || src[i] != b'[' {
        return (0, false);
    }
    let mut j = i + 1;
    while j < src.len() && src[j] == b'=' {
        j += 1;
    }
    if j < src.len() && src[j] == b'[' {
        return (j - i - 1, true);
    }
    (0, false)
}

fn lua_long_close(src: &[u8], i: usize, lvl: usize) -> (usize, bool) {
    let mut closer = vec![b']'];
    closer.extend(std::iter::repeat_n(b'=', lvl));
    closer.push(b']');
    scan_until(src, i + lvl + 2, &closer)
}

enum Tok {
    None,
    Advance(usize),
    Template(usize),
    PyFString { start: usize, quote: usize, delim: [u8; 3], delim_len: usize },
}

impl Classifier<'_> {
    fn add(&mut self, start: usize, end: usize, class: Class, open: bool) {
        let end = end.min(self.src.len());
        if end > start {
            self.out.push(Range { start, end, class, open });
        }
    }

    /// Iterative state machine for scanning code, JS/TS template literals
    /// (`${…}`), and Python f-strings (`{…}` / `:spec`) with O(1) call stack.
    fn code(&mut self, mut i: usize, interp: bool) -> usize {
        enum Frame {
            Code { interp: bool, depth: usize },
            Template { seg: usize },
            PyFString { seg: usize, delim: [u8; 3], delim_len: usize },
            PyField { depth: isize },
            PySpec { seg: usize },
        }

        let n = self.src.len();
        let mut stack = vec![Frame::Code { interp, depth: 0 }];

        while let Some(top) = stack.last_mut() {
            match top {
                Frame::Code { interp, depth } => {
                    let is_interp = *interp;
                    let mut action: Option<Tok> = None;
                    let mut closed = false;
                    while i < n {
                        if !is_interp && i > self.last {
                            return n;
                        }
                        let b = self.src[i];
                        if b == b'\n' {
                            i += 1;
                            if !self.pending.is_empty() {
                                i = self.heredoc_bodies(i);
                            }
                            continue;
                        }
                        if is_interp {
                            if b == b'{' {
                                *depth += 1;
                            } else if b == b'}' {
                                if *depth == 0 {
                                    i += 1;
                                    closed = true;
                                    break;
                                }
                                *depth -= 1;
                            }
                        }
                        match self.token_step(i) {
                            Tok::None => i += 1,
                            Tok::Advance(j) => i = j,
                            tok => {
                                action = Some(tok);
                                break;
                            }
                        }
                    }
                    if let Some(tok) = action {
                        match tok {
                            Tok::Template(start) => {
                                stack.push(Frame::Template { seg: start });
                                i = start + 1;
                            }
                            Tok::PyFString { start, quote, delim, delim_len } => {
                                stack.push(Frame::PyFString { seg: start, delim, delim_len });
                                i = quote + delim_len;
                            }
                            _ => unreachable!(),
                        }
                        continue;
                    }
                    stack.pop();
                    if closed {
                        if let Some(Frame::Template { seg }) = stack.last_mut() {
                            if i >= n {
                                // Matches recursive `if j >= n { return n; }`: unwind open templates.
                                stack.pop();
                                return n;
                            }
                            *seg = i - 1;
                        }
                    } else {
                        // Hit EOF inside code or unclosed `${…}` interpolation: unwind.
                        return n;
                    }
                }
                Frame::Template { seg } => {
                    let mut entered_interp = false;
                    let mut finished = false;
                    while i < n {
                        let c = self.src[i];
                        if c == b'\\' {
                            i += 2;
                            continue;
                        } else if c == b'`' {
                            self.add(*seg, i + 1, Class::String, false);
                            i += 1;
                            finished = true;
                            break;
                        } else if c == b'$' && i + 1 < n && self.src[i + 1] == b'{' {
                            self.add(*seg, i + 2, Class::String, false);
                            i += 2;
                            entered_interp = true;
                            break;
                        }
                        i += 1;
                    }
                    if entered_interp {
                        stack.push(Frame::Code { interp: true, depth: 0 });
                    } else if finished {
                        stack.pop();
                    } else {
                        self.add(*seg, n, Class::String, true);
                        i = n;
                        stack.pop();
                    }
                }
                Frame::PyFString { seg, delim, delim_len } => {
                    let delim = *delim;
                    let delim_len = *delim_len;
                    let d = &delim[..delim_len];
                    let mut entered_field = false;
                    let mut finished = false;
                    while i < n {
                        let b = self.src[i];
                        if b == b'\\' {
                            if i + 1 < n && (self.src[i + 1] == b'{' || self.src[i + 1] == b'}') {
                                i += 1;
                            } else {
                                i += 2;
                            }
                            continue;
                        } else if hp(self.src, i, d) {
                            let mut end = i + delim_len;
                            while delim_len == 3 && end < n && self.src[end] == d[0] {
                                end += 1;
                            }
                            self.add(*seg, end, Class::String, false);
                            i = end;
                            finished = true;
                            break;
                        } else if b == b'\n' && delim_len == 1 {
                            self.add(*seg, i, Class::String, true);
                            finished = true;
                            break;
                        } else if b == b'{' || b == b'}' {
                            if i + 1 < n && self.src[i + 1] == b {
                                i += 2;
                                continue;
                            }
                            if b == b'{' {
                                self.add(*seg, i + 1, Class::String, false);
                                i += 1;
                                entered_field = true;
                                break;
                            }
                        }
                        i += 1;
                    }
                    if entered_field {
                        stack.push(Frame::PyField { depth: 0 });
                    } else if finished {
                        stack.pop();
                    } else {
                        self.add(*seg, n, Class::String, true);
                        i = n;
                        stack.pop();
                    }
                }
                Frame::PyField { depth } => {
                    let mut action: Option<Tok> = None;
                    let mut enter_spec = false;
                    let mut closed = false;
                    while i < n {
                        let b = self.src[i];
                        if b == b'(' || b == b'[' || b == b'{' {
                            *depth += 1;
                        } else if b == b')' || b == b']' {
                            *depth -= 1;
                        } else if b == b'}' {
                            if *depth == 0 {
                                i += 1;
                                closed = true;
                                break;
                            }
                            *depth -= 1;
                        } else if *depth == 0 && b == b':' {
                            i += 1;
                            enter_spec = true;
                            break;
                        } else if *depth == 0 && b == b'!' && !(i + 1 < n && self.src[i + 1] == b'=') {
                            // !r / !s / !a
                        } else {
                            match self.token_step(i) {
                                Tok::None => {}
                                Tok::Advance(j) => {
                                    i = j;
                                    continue;
                                }
                                tok => {
                                    action = Some(tok);
                                    break;
                                }
                            }
                        }
                        i += 1;
                    }
                    if let Some(tok) = action {
                        match tok {
                            Tok::Template(start) => {
                                stack.push(Frame::Template { seg: start });
                                i = start + 1;
                            }
                            Tok::PyFString { start, quote, delim, delim_len } => {
                                stack.push(Frame::PyFString { seg: start, delim, delim_len });
                                i = quote + delim_len;
                            }
                            _ => unreachable!(),
                        }
                        continue;
                    }
                    if enter_spec {
                        *top = Frame::PySpec { seg: i };
                        continue;
                    }
                    stack.pop();
                    if closed {
                        match stack.last_mut() {
                            Some(Frame::PyFString { seg, .. }) => *seg = i - 1,
                            Some(Frame::PySpec { seg }) => *seg = i,
                            _ => {}
                        }
                    } else {
                        // Unclosed f-string field: unwind enclosing f-string/spec frames without emitting extra ranges.
                        i = n;
                        while matches!(
                            stack.last(),
                            Some(Frame::PyFString { .. } | Frame::PySpec { .. } | Frame::PyField { .. })
                        ) {
                            stack.pop();
                        }
                    }
                }
                Frame::PySpec { seg } => {
                    let mut entered_field = false;
                    let mut closed = false;
                    while i < n {
                        match self.src[i] {
                            b'}' => {
                                self.add(*seg, i, Class::String, false);
                                i += 1;
                                closed = true;
                                break;
                            }
                            b'{' => {
                                self.add(*seg, i, Class::String, false);
                                i += 1;
                                entered_field = true;
                                break;
                            }
                            _ => i += 1,
                        }
                    }
                    if entered_field {
                        stack.push(Frame::PyField { depth: 0 });
                    } else {
                        if !closed {
                            self.add(*seg, n, Class::String, true);
                            i = n;
                        }
                        stack.pop();
                        if closed {
                            match stack.last_mut() {
                                Some(Frame::PyFString { seg, .. }) => *seg = i - 1,
                                Some(Frame::PySpec { seg }) => *seg = i,
                                _ => {}
                            }
                        } else {
                            while matches!(
                                stack.last(),
                                Some(Frame::PyFString { .. } | Frame::PySpec { .. } | Frame::PyField { .. })
                            ) {
                                stack.pop();
                            }
                        }
                    }
                }
            }
        }
        i
    }

    fn prev_ident(&self, i: usize) -> bool {
        i > 0 && is_ident_byte(self.src[i - 1])
    }

    fn at_line_start(&self, i: usize) -> bool {
        i == 0 || self.src[i - 1] == b'\n'
    }

    /// token_step: a comment or string starting at i, either consumed directly
    /// (`Tok::Advance`) or pushing an interpolated string frame (`Tok::Template`
    /// / `Tok::PyFString`).
    fn token_step(&mut self, i: usize) -> Tok {
        let src = self.src;
        let n = src.len();
        let lg = self.lg;
        let b = src[i];

        if lg.ruby_block && b == b'=' && self.at_line_start(i) && hp(src, i, b"=begin") {
            let (mut end, mut closed) = (n, false);
            for j in i..n {
                if src[j] == b'\n' && hp(src, j + 1, b"=end") {
                    end = line_end(src, j + 1);
                    closed = true;
                    break;
                }
            }
            self.add(i, end, Class::Comment, !closed);
            return Tok::Advance(end);
        }
        if lg.zig {
            if b == b'\\' && i + 1 < n && src[i + 1] == b'\\' {
                let end = line_end(src, i);
                self.add(i, end, Class::String, false);
                return Tok::Advance(end);
            }
            if b == b'@' && i + 1 < n && src[i + 1] == b'"' {
                let (end, _) = self.scan_escaped(i + 2, b'"', false);
                return Tok::Advance(end);
            }
        }
        if lg.lua_long && b == b'-' && hp(src, i, b"--") {
            let (lvl, ok) = lua_long_open(src, i + 2);
            if ok {
                let (end, closed) = lua_long_close(src, i + 2, lvl);
                self.add(i, end, Class::Comment, !closed);
                return Tok::Advance(end);
            }
        }
        for m in lg.line {
            if hp(src, i, m) {
                let end = line_end(src, i);
                self.add(i, end, Class::Comment, false);
                return Tok::Advance(end);
            }
        }
        if b == b'#' && self.hash_comment(i) {
            let end = line_end(src, i);
            self.add(i, end, Class::Comment, false);
            return Tok::Advance(end);
        }
        if lg.block && b == b'/' && i + 1 < n && src[i + 1] == b'*' {
            let (end, closed) = self.block_comment(i);
            self.add(i, end, Class::Comment, !closed);
            return Tok::Advance(end);
        }
        if lg.regex && b == b'/' {
            if let Some(end) = self.regex_literal(i) {
                self.add(i, end, Class::String, false);
                return Tok::Advance(end);
            }
        }
        if lg.lua_long && b == b'[' {
            let (lvl, ok) = lua_long_open(src, i);
            if ok {
                let (end, closed) = lua_long_close(src, i, lvl);
                self.add(i, end, Class::String, !closed);
                return Tok::Advance(end);
            }
        }
        let pref = self.prefixed(i);
        if !matches!(pref, Tok::None) {
            return pref;
        }
        if lg.heredoc != Heredoc::None && b == b'<' {
            if let Some(j) = self.heredoc_start(i) {
                return Tok::Advance(j);
            }
        }
        match b {
            b'"' => {
                if lg.yaml && !self.yaml_value_start(i) {
                    return Tok::None;
                }
                if lg.csharp && hp(src, i, b"\"\"\"") {
                    return Tok::Advance(self.cs_raw(i, i));
                }
                if lg.triple && hp(src, i, b"\"\"\"") {
                    return Tok::Advance(self.triple_quoted(i, i, b"\"\"\"", lg.triple_esc));
                }
                let (end, closed) = self.scan_escaped(i + 1, b'"', lg.multiline);
                self.add(i, end, Class::String, !closed);
                Tok::Advance(end)
            }
            b'\'' => self.single_quote(i).map_or(Tok::None, Tok::Advance),
            b'`' => match lg.bt {
                Bt::Raw => {
                    let (end, closed) = scan_until(src, i + 1, b"`");
                    self.add(i, end, Class::String, !closed);
                    Tok::Advance(end)
                }
                Bt::Template => Tok::Template(i),
                Bt::String => {
                    let (end, closed) = self.scan_escaped(i + 1, b'`', true);
                    self.add(i, end, Class::String, !closed);
                    Tok::Advance(end)
                }
                Bt::None => Tok::None,
            },
            _ => Tok::None,
        }
    }

    fn hash_comment(&self, i: usize) -> bool {
        match self.lg.hash {
            Hash::Always => true,
            Hash::Php => !(i + 1 < self.src.len() && self.src[i + 1] == b'['),
            Hash::Word => {
                if i == 0 {
                    return true;
                }
                matches!(self.src[i - 1], b' ' | b'\t' | b'\n' | b'\r' | b';' | b'|' | b'&' | b'(' | b')')
            }
            Hash::None => false,
        }
    }

    fn yaml_value_start(&self, i: usize) -> bool {
        let mut j = i as isize - 1;
        while j >= 0 && (self.src[j as usize] == b' ' || self.src[j as usize] == b'\t') {
            j -= 1;
        }
        if j < 0 || self.src[j as usize] == b'\n' {
            return true;
        }
        b":-[{,?".contains(&self.src[j as usize])
    }

    fn single_quote(&mut self, i: usize) -> Option<usize> {
        let src = self.src;
        let n = src.len();
        let lg = self.lg;
        if lg.yaml && !self.yaml_value_start(i) {
            return None;
        }
        if lg.jsx_prose && self.prev_ident(i) {
            return Some(i + 1);
        }
        if lg.python && hp(src, i, b"'''") {
            return Some(self.triple_quoted(i, i, b"'''", true));
        }
        match lg.sq {
            Sq::Raw => {
                let (end, closed) = scan_until(src, i + 1, b"'");
                self.add(i, end, Class::String, !closed);
                return Some(end);
            }
            Sq::Char => {
                if self.digit_separator(i) {
                    return Some(i + 1);
                }
            }
            Sq::Rust => {
                if i + 1 < n && src[i + 1] != b'\\' {
                    let (_, size) = decode_rune(&src[i + 1..]);
                    if src[i + 1] == b'\'' || src[i + 1] == b'\n' || i + 1 + size >= n || src[i + 1 + size] != b'\'' {
                        return Some(i + 1);
                    }
                    self.add(i, i + 2 + size, Class::String, false);
                    return Some(i + 2 + size);
                }
            }
            Sq::String => {}
        }
        let (end, closed) = self.scan_escaped(i + 1, b'\'', lg.multiline);
        self.add(i, end, Class::String, !closed);
        Some(end)
    }

    fn digit_separator(&self, i: usize) -> bool {
        let mut j = i;
        while j > 0 {
            let p = self.src[j - 1];
            if p.is_ascii_alphanumeric() || p == b'_' || p == b'\'' || p == b'.' {
                j -= 1;
                continue;
            }
            break;
        }
        j < i && self.src[j].is_ascii_digit()
    }

    fn prefixed(&mut self, i: usize) -> Tok {
        let src = self.src;
        let n = src.len();
        let lg = self.lg;
        if self.prev_ident(i) {
            return Tok::None;
        }
        let b = src[i];
        if lg.python && b"rRbBfFuUtT".contains(&b) {
            let mut j = i + 1;
            if j < n && b"rRbBfFtT".contains(&src[j]) {
                j += 1;
            }
            if j < n && (src[j] == b'"' || src[j] == b'\'') {
                let q = src[j];
                let triple = [q, q, q];
                let delim_len = if hp(src, j, &triple) { 3 } else { 1 };
                if src[i..j].iter().any(|c| b"fFtT".contains(c)) {
                    return Tok::PyFString { start: i, quote: j, delim: triple, delim_len };
                }
                if delim_len == 3 {
                    return Tok::Advance(self.triple_quoted(i, j, &triple, true));
                }
                let (end, closed) = self.scan_escaped(j + 1, q, false);
                self.add(i, end, Class::String, !closed);
                return Tok::Advance(end);
            }
        }
        if lg.rust_raw && (b == b'r' || b == b'b' || b == b'c') {
            let mut j = i;
            if b != b'r' && j + 1 < n && src[j + 1] == b'r' {
                j += 1;
            }
            if src[j] == b'r' {
                let mut k = j + 1;
                while k < n && src[k] == b'#' {
                    k += 1;
                }
                if k < n && src[k] == b'"' {
                    let mut closer = vec![b'"'];
                    closer.extend(std::iter::repeat_n(b'#', k - j - 1));
                    let (end, closed) = scan_until(src, k + 1, &closer);
                    self.add(i, end, Class::String, !closed);
                    return Tok::Advance(end);
                }
            }
        }
        if lg.cpp_raw {
            let mut j = i;
            for p in [&b"u8R"[..], b"uR", b"UR", b"LR", b"R"] {
                if hp(src, i, p) && hp(src, i + p.len(), b"\"") {
                    j = i + p.len() + 1;
                    break;
                }
            }
            if j > i {
                let mut k = j;
                while k < n && k - j <= 16 && src[k] != b'(' && src[k] != b'\n' {
                    k += 1;
                }
                if k < n && src[k] == b'(' {
                    let mut closer = vec![b')'];
                    closer.extend_from_slice(&src[j..k]);
                    closer.push(b'"');
                    let (end, closed) = scan_until(src, k + 1, &closer);
                    self.add(i, end, Class::String, !closed);
                    return Tok::Advance(end);
                }
            }
        }
        if lg.csharp && (b == b'@' || b == b'$') {
            let mut j = i;
            let mut verbatim = false;
            while j < n && (src[j] == b'@' || src[j] == b'$') {
                verbatim = verbatim || src[j] == b'@';
                j += 1;
            }
            if j < n && src[j] == b'"' {
                if verbatim {
                    let (end, closed) = self.cs_verbatim(j + 1);
                    self.add(i, end, Class::String, !closed);
                    return Tok::Advance(end);
                }
                if hp(src, j, b"\"\"\"") {
                    return Tok::Advance(self.cs_raw(i, j));
                }
                let (end, closed) = self.scan_escaped(j + 1, b'"', false);
                self.add(i, end, Class::String, !closed);
                return Tok::Advance(end);
            }
        }
        if lg.swift_raw && b == b'#' {
            let mut k = i;
            while k < n && src[k] == b'#' {
                k += 1;
            }
            if k < n && src[k] == b'"' {
                let hashes = k - i;
                let mut closer = vec![b'"'];
                if hp(src, k, b"\"\"\"") {
                    closer = b"\"\"\"".to_vec();
                    k += 2;
                }
                closer.extend(std::iter::repeat_n(b'#', hashes));
                let (end, closed) = scan_until(src, k + 1, &closer);
                self.add(i, end, Class::String, !closed);
                return Tok::Advance(end);
            }
        }
        Tok::None
    }

    fn regex_literal(&self, i: usize) -> Option<usize> {
        let src = self.src;
        let n = src.len();
        if i + 1 >= n || src[i + 1] == b'>' || !self.expr_start(i) {
            return None;
        }
        let mut in_class = false;
        let mut k = i + 1;
        while k < n {
            match src[k] {
                b'\\' => k += 1,
                b'\n' | b'\r' => return None,
                b'[' => in_class = true,
                b']' => in_class = false,
                b'/' if !in_class => {
                    k += 1;
                    while k < n && src[k].is_ascii_alphabetic() {
                        k += 1;
                    }
                    return Some(k);
                }
                _ => {}
            }
            k += 1;
        }
        None
    }

    fn expr_start(&self, i: usize) -> bool {
        let src = self.src;
        let mut j = i as isize - 1;
        let mut last = self.out.len() as isize - 1;
        while j >= 0 {
            match src[j as usize] {
                b' ' | b'\t' | b'\n' | b'\r' => {
                    j -= 1;
                    continue;
                }
                _ => {}
            }
            while last >= 0 && self.out[last as usize].start as isize > j {
                last -= 1;
            }
            if last >= 0 && j < self.out[last as usize].end as isize {
                let r = self.out[last as usize];
                if r.class != Class::Comment {
                    return src[j as usize] == b'{' && r.end as isize == j + 1;
                }
                j = r.start as isize - 1;
                continue;
            }
            break;
        }
        if j < 0 {
            return true;
        }
        let ju = j as usize;
        if b"(,=:[!&|?{};+-*%>~^".contains(&src[ju]) {
            return true;
        }
        if !is_ident_byte(src[ju]) {
            return false;
        }
        let mut k = ju;
        while k > 0 && is_ident_byte(src[k - 1]) {
            k -= 1;
        }
        matches!(
            &src[k..ju + 1],
            b"return"
                | b"typeof"
                | b"case"
                | b"do"
                | b"else"
                | b"in"
                | b"of"
                | b"new"
                | b"delete"
                | b"void"
                | b"throw"
                | b"yield"
                | b"await"
                | b"instanceof"
        )
    }

    fn scan_escaped(&self, mut j: usize, q: u8, multiline: bool) -> (usize, bool) {
        let src = self.src;
        let n = src.len();
        while j < n {
            let c = src[j];
            if c == b'\\' {
                j += 2;
                continue;
            }
            if c == q {
                return (j + 1, true);
            }
            if c == b'\n' && !multiline {
                return (j, false);
            }
            j += 1;
        }
        (n, false)
    }

    fn triple_quoted(&mut self, start: usize, quote: usize, delim: &[u8], escapes: bool) -> usize {
        let src = self.src;
        let n = src.len();
        let mut j = quote + 3;
        while j < n {
            if escapes && src[j] == b'\\' {
                j += 2;
                continue;
            }
            if hp(src, j, delim) {
                let mut end = j + 3;
                while end < n && src[end] == delim[0] {
                    end += 1;
                }
                self.add(start, end, Class::String, false);
                return end;
            }
            j += 1;
        }
        self.add(start, n, Class::String, true);
        n
    }

    fn cs_verbatim(&self, mut j: usize) -> (usize, bool) {
        let src = self.src;
        let n = src.len();
        while j < n {
            if src[j] == b'"' {
                if j + 1 < n && src[j + 1] == b'"' {
                    j += 2;
                    continue;
                }
                return (j + 1, true);
            }
            j += 1;
        }
        (n, false)
    }

    fn cs_raw(&mut self, start: usize, quote: usize) -> usize {
        let src = self.src;
        let n = src.len();
        let mut k = quote;
        while k < n && src[k] == b'"' {
            k += 1;
        }
        let closer = vec![b'"'; k - quote];
        let (end, closed) = scan_until(src, k, &closer);
        self.add(start, end, Class::String, !closed);
        end
    }

    fn block_comment(&self, i: usize) -> (usize, bool) {
        let src = self.src;
        let n = src.len();
        let mut depth = 0isize;
        let mut j = i;
        while j < n {
            if hp(src, j, b"/*") && (depth == 0 || self.lg.nest_block) {
                depth += 1;
                j += 2;
                continue;
            }
            if hp(src, j, b"*/") {
                depth -= 1;
                j += 2;
                if depth == 0 {
                    return (j, true);
                }
                continue;
            }
            j += 1;
        }
        (n, false)
    }

    fn heredoc_start(&mut self, i: usize) -> Option<usize> {
        let src = self.src;
        let n = src.len();
        let mut j = i;
        match self.lg.heredoc {
            Heredoc::Php => {
                if !hp(src, i, b"<<<") {
                    return None;
                }
                j += 3;
                while j < n && (src[j] == b' ' || src[j] == b'\t') {
                    j += 1;
                }
            }
            Heredoc::Sh => {
                if !hp(src, i, b"<<") || hp(src, i, b"<<<") {
                    return None;
                }
                j += 2;
                if j < n && src[j] == b'-' {
                    j += 1;
                }
                while j < n && (src[j] == b' ' || src[j] == b'\t') {
                    j += 1;
                }
            }
            Heredoc::Ruby => {
                if !hp(src, i, b"<<") {
                    return None;
                }
                j += 2;
                let mut bare = true;
                if j < n && (src[j] == b'~' || src[j] == b'-') {
                    j += 1;
                    bare = false;
                }
                if bare && j < n && !src[j].is_ascii_uppercase() && src[j] != b'"' && src[j] != b'\'' {
                    return None;
                }
            }
            Heredoc::None => {}
        }
        let mut quote = 0u8;
        if j < n && (src[j] == b'\'' || src[j] == b'"') {
            quote = src[j];
            j += 1;
        }
        let mut k = j;
        while k < n && is_ident_byte(src[k]) {
            k += 1;
        }
        if k == j || src[j].is_ascii_digit() {
            return None;
        }
        let id = src[j..k].to_vec();
        if quote != 0 {
            if k >= n || src[k] != quote {
                return None;
            }
            k += 1;
        }
        self.pending.push(id);
        Some(k)
    }

    fn heredoc_bodies(&mut self, mut i: usize) -> usize {
        let src = self.src;
        let n = src.len();
        let pending = std::mem::take(&mut self.pending);
        for id in &pending {
            let start = i;
            let mut closed = false;
            while i < n {
                let e = line_end(src, i);
                let line = &src[i..e];
                let ws = line.iter().take_while(|&&c| c == b' ' || c == b'\t').count();
                let t = &line[ws..];
                if t.starts_with(id) && (t.len() == id.len() || !is_ident_byte(t[id.len()])) {
                    i = e - t.len() + id.len();
                    closed = true;
                    break;
                }
                i = e + 1;
            }
            if i > n {
                i = n;
            }
            self.add(start, i, Class::String, !closed);
        }
        // self.pending was taken above: the queue is empty again.
        i
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lang_table() {
        assert_eq!(lang_for_base(b"x.GO").name, "go");
        assert_eq!(lang_for_base("x.\u{212A}ts".as_bytes()).name, "kotlin"); // Kelvin sign lowers to k
        assert_eq!(lang_for_base("x.z\u{130}g".as_bytes()).name, "zig"); // İ lowers to i
        assert_eq!(lang_for_base(b"Rakefile").name, "ruby");
        assert_eq!(lang_for_base(b"rakefile").name, "generic");
        assert_eq!(lang_for_base(b"a.c++").name, "cpp");
        assert_eq!(lang_for_base(b"noext").name, "generic");
        assert!(!lang_for_base(b"a.txt").known);
    }

    #[test]
    fn base_both_flavours() {
        assert_eq!(base(b"a/b/c.go", false), b"c.go");
        assert_eq!(base(b"a\\b\\c.go", false), b"a\\b\\c.go");
        assert_eq!(base(b"C:\\a\\c.go", true), b"c.go");
        assert_eq!(base(b"C:", true), b"\\");
        assert_eq!(base(b"/", false), b"/");
        assert_eq!(base(b"", false), b".");
        assert_eq!(base(b"a/b/", false), b"b");
    }

    #[test]
    fn classifies() {
        let r = classified_ranges(b"x := \"a\" // c\n", &GO);
        assert_eq!(
            r,
            vec![
                Range { start: 5, end: 8, class: Class::String, open: false },
                Range { start: 9, end: 13, class: Class::Comment, open: false }
            ]
        );
        // a JS template's ${...} is code; the text around it is string
        let src = b"`a ${b} c`";
        let r = classified_ranges(src, &JS);
        assert_eq!(class_of(5, &r), (Class::Code, false));
        assert_eq!(class_of(1, &r).0, Class::String);
        assert_eq!(class_of(8, &r).0, Class::String);
        // unclosed: open
        assert_eq!(class_of(5, &classified_ranges(b"s = 'abc", &PYTHON)), (Class::String, true));
    }
}
