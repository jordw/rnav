//! Port of internal/codeindex/ondemand/leanto_test.go: the outlines of one
//! program compiled by leanto into six languages (testdata/leanto, see its
//! README). The expected API comes from the Lean sources
//! (testdata/leanto/expected.json), never from rnav's own output.
use parsers::{parse, SymbolInfo};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn leanto_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata").join("leanto")
}

// ------------------------------------------------------------ tiny JSON

#[derive(Debug)]
enum Json {
    Null,
    Bool(bool),
    Num,
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) {
        self.ws();
        assert_eq!(self.s[self.i], c, "JSON: want {:?} at {}", c as char, self.i);
        self.i += 1;
    }
    fn string(&mut self) -> String {
        self.eat(b'"');
        let mut out = Vec::new();
        loop {
            let c = self.s[self.i];
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let e = self.s[self.i];
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let h = std::str::from_utf8(&self.s[self.i..self.i + 4]).unwrap();
                            self.i += 4;
                            let c = char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap();
                            out.extend_from_slice(c.to_string().as_bytes());
                        }
                        other => out.push(other),
                    }
                }
                c => out.push(c),
            }
        }
        String::from_utf8(out).unwrap()
    }
    fn value(&mut self) -> Json {
        self.ws();
        match self.s[self.i] {
            b'{' => {
                self.i += 1;
                let mut m = BTreeMap::new();
                self.ws();
                if self.s[self.i] == b'}' {
                    self.i += 1;
                    return Json::Obj(m);
                }
                loop {
                    let k = self.string();
                    self.eat(b':');
                    m.insert(k, self.value());
                    self.ws();
                    self.i += 1;
                    if self.s[self.i - 1] == b'}' {
                        return Json::Obj(m);
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                self.ws();
                if self.s[self.i] == b']' {
                    self.i += 1;
                    return Json::Arr(v);
                }
                loop {
                    v.push(self.value());
                    self.ws();
                    self.i += 1;
                    if self.s[self.i - 1] == b']' {
                        return Json::Arr(v);
                    }
                }
            }
            b'"' => Json::Str(self.string()),
            b't' => {
                self.i += 4;
                Json::Bool(true)
            }
            b'f' => {
                self.i += 5;
                Json::Bool(false)
            }
            b'n' => {
                self.i += 4;
                Json::Null
            }
            _ => {
                while self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                {
                    self.i += 1;
                }
                Json::Num
            }
        }
    }
}

impl Json {
    fn get(&self, k: &str) -> Option<&Json> {
        match self {
            Json::Obj(m) => m.get(k),
            _ => None,
        }
    }
    fn arr(&self, k: &str) -> &[Json] {
        match self.get(k) {
            Some(Json::Arr(v)) => v,
            _ => &[],
        }
    }
    fn str(&self, k: &str) -> &str {
        match self.get(k) {
            Some(Json::Str(s)) => s,
            _ => "",
        }
    }
    fn bool(&self, k: &str) -> bool {
        matches!(self.get(k), Some(Json::Bool(true)))
    }
    fn strs(&self, k: &str) -> Vec<String> {
        self.arr(k)
            .iter()
            .map(|j| match j {
                Json::Str(s) => s.clone(),
                _ => panic!("want strings in {k}"),
            })
            .collect()
    }
}

// ---------------------------------------------------- expected API model

struct Ctor {
    name: String,
    args: Vec<String>,
}
struct Type {
    name: String,
    kind: String,
    fields: Vec<String>,
    ctors: Vec<Ctor>,
    is_enum: bool,
}
struct Func {
    name: String,
    private: bool,
    lean_private: bool,
}
struct Module {
    types: Vec<Type>,
    functions: Vec<Func>,
}

fn modules() -> BTreeMap<String, Module> {
    let raw = std::fs::read(leanto_dir().join("expected.json")).unwrap();
    let j = P { s: &raw, i: 0 }.value();
    let Json::Obj(m) = j else { panic!("expected.json: not an object") };
    m.into_iter()
        .map(|(name, v)| {
            let types = v
                .arr("types")
                .iter()
                .map(|t| Type {
                    name: t.str("name").to_string(),
                    kind: t.str("kind").to_string(),
                    fields: t.strs("fields"),
                    ctors: t
                        .arr("ctors")
                        .iter()
                        .map(|c| Ctor { name: c.str("name").to_string(), args: c.strs("args") })
                        .collect(),
                    is_enum: t.bool("enum"),
                })
                .collect();
            let functions = v
                .arr("functions")
                .iter()
                .map(|f| Func {
                    name: f.str("name").to_string(),
                    private: f.bool("private"),
                    lean_private: f.bool("lean_private"),
                })
                .collect();
            (name, Module { types, functions })
        })
        .collect()
}

// ------------------------------------------------------- name rendering

fn upper_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_lowercase().chain(c).collect(),
        None => String::new(),
    }
}

/// camelCase / PascalCase to snake_case, acronyms kept together
/// (ORSet -> or_set, luhnDouble -> luhn_double, fnv1a -> fnv1a).
fn snake(s: &str) -> String {
    let r: Vec<char> = s.chars().collect();
    let mut b = String::new();
    for (i, &c) in r.iter().enumerate() {
        if c.is_uppercase() {
            let prev_lower = i > 0 && (r[i - 1].is_lowercase() || r[i - 1].is_numeric());
            let acronym_end = i > 0 && r[i - 1].is_uppercase() && i + 1 < r.len() && r[i + 1].is_lowercase();
            if prev_lower || acronym_end {
                b.push('_');
            }
            b.extend(c.to_lowercase());
            continue;
        }
        b.push(c);
    }
    b
}

/// A dotted Lean name rendered part by part, joined by sep.
fn join(name: &str, part: fn(&str) -> String, sep: &str) -> String {
    name.split('.').map(part).collect::<Vec<_>>().join(sep)
}

fn ident(s: &str) -> String {
    s.to_string()
}

type Scope = fn(&[SymbolInfo], &str, &str) -> i64;

/// How leanto renders Lean declarations in one language (Go's leantoLang).
struct Lang {
    dir: &'static str,
    ext: &'static str,
    func: fn(&str, bool) -> String,
    field: fn(&str) -> String,
    type_kinds: &'static [&'static str],
    fn_kinds: &'static [&'static str],
    struct_fields: bool,
    ctor_type: Option<fn(&str, &str) -> String>,
    enum_ctor: Option<fn(&str, &str) -> String>,
    ctor_fields: bool,
    scope: Option<Scope>,
}

/// leantoNested: a module wrapped in a type (Java's final class, Ruby's
/// module), constructor types nested in the inductive's type.
fn nested(syms: &[SymbolInfo], module: &str, owner: &str) -> i64 {
    let m = syms.iter().position(|s| s.name == module.as_bytes() && s.typ == "class").map_or(-1, |i| i as i64);
    if owner.is_empty() || m < 0 {
        return m;
    }
    syms.iter()
        .position(|s| s.name == owner.as_bytes() && (s.typ == "class" || s.typ == "interface") && s.parent_index == m)
        .map_or(-1, |i| i as i64)
}

fn langs() -> Vec<Lang> {
    vec![
        // Go: exported PascalCase; @[leanto private] unexported. Struct
        // fields are not symbols. Inductives: an interface plus one struct
        // per constructor; enums: a string type plus constants.
        Lang {
            dir: "go",
            ext: ".go",
            func: |n, private| {
                let s = join(n, upper_first, "");
                if private {
                    lower_first(&s)
                } else {
                    s
                }
            },
            field: ident,
            type_kinds: &["struct", "type", "interface"],
            fn_kinds: &["function"],
            struct_fields: false,
            ctor_type: Some(|t, c| format!("{t}{}", upper_first(c))),
            enum_ctor: Some(|t, c| format!("{t}{}", upper_first(c))),
            ctor_fields: false,
            scope: None,
        },
        // Java: one final class per module; defs are static methods named
        // Type_method. Record components are the fields.
        Lang {
            dir: "java",
            ext: ".java",
            func: |n, _| n.replace('.', "_"),
            field: ident,
            type_kinds: &["class", "enum", "interface"],
            fn_kinds: &["method"],
            struct_fields: true,
            ctor_type: Some(|_, c| upper_first(c)),
            enum_ctor: None,
            ctor_fields: true,
            scope: Some(nested),
        },
        // Python: snake_case defs, _-prefixed when private.
        Lang {
            dir: "py",
            ext: ".py",
            func: |n, private| {
                let s = join(n, snake, "_");
                if private {
                    format!("_{s}")
                } else {
                    s
                }
            },
            field: ident,
            type_kinds: &["class", "type"],
            fn_kinds: &["function"],
            struct_fields: false,
            ctor_type: Some(|_, c| upper_first(c)),
            enum_ctor: None,
            ctor_fields: false,
            scope: None,
        },
        // Ruby: module_function defs in snake_case; Data.define constants
        // whose members are fields.
        Lang {
            dir: "rb",
            ext: ".rb",
            func: |n, _| join(n, snake, "_"),
            field: snake,
            type_kinds: &["constant", "class"],
            fn_kinds: &["method"],
            struct_fields: true,
            ctor_type: Some(|_, c| upper_first(c)),
            enum_ctor: None,
            ctor_fields: true,
            scope: Some(nested),
        },
        // Rust: snake_case fns; struct fields and enum variants are not symbols.
        Lang {
            dir: "rs",
            ext: ".rs",
            func: |n, _| join(n, snake, "_"),
            field: ident,
            type_kinds: &["struct", "type", "enum"],
            fn_kinds: &["function"],
            struct_fields: false,
            ctor_type: None,
            enum_ctor: None,
            ctor_fields: false,
            scope: None,
        },
        // TypeScript: interfaces, union type aliases; defs Type_method.
        Lang {
            dir: "ts",
            ext: ".ts",
            func: |n, _| n.replace('.', "_"),
            field: ident,
            type_kinds: &["interface", "type", "class"],
            fn_kinds: &["function"],
            struct_fields: false,
            ctor_type: None,
            enum_ctor: None,
            ctor_fields: false,
            scope: None,
        },
    ]
}

/// leantoMissing: the expected declarations of `module` that syms lacks, or
/// has in the wrong scope or on a line that does not name it.
fn missing(lang: &Lang, mod_name: &str, module: &Module, src: &[u8], syms: &[SymbolInfo]) -> Vec<String> {
    let mut out = Vec::new();
    let text = String::from_utf8_lossy(src);
    let lines: Vec<&str> = text.split('\n').collect();
    let scope = |owner: &str| lang.scope.map_or(-1, |f| f(syms, mod_name, owner));
    let name_of = |s: &SymbolInfo| String::from_utf8_lossy(&s.name).into_owned();
    let find = |name: &str, kinds: &[&str], owner: &str, out: &mut Vec<String>| -> i64 {
        for (i, s) in syms.iter().enumerate() {
            let n = name_of(s);
            if n != name && n != format!("{name}_") {
                continue;
            }
            for &k in kinds {
                if s.typ != k {
                    continue;
                }
                let want = scope(owner);
                if s.parent_index != want {
                    let got = if s.parent_index >= 0 {
                        name_of(&syms[s.parent_index as usize])
                    } else {
                        "top level".to_string()
                    };
                    out.push(format!("{k} {n}: parent {got}, want index {want}"));
                }
                let l = s.start_line as usize;
                if l < 1 || l > lines.len() || !lines[l - 1].contains(&n) || s.end_line < s.start_line {
                    out.push(format!("{k} {n}: span L{}-{} does not start at its name", s.start_line, s.end_line));
                }
                return i as i64;
            }
        }
        -1
    };
    let find_suffix =
        |suffix: &str, kinds: &[&str]| syms.iter().any(|s| name_of(s).ends_with(suffix) && kinds.contains(&s.typ));
    let has_field = |parent: i64, name: &str| {
        syms.iter().any(|s| s.typ == "field" && s.parent_index == parent && s.name == name.as_bytes())
    };
    let fields = |parent: i64, what: &str, names: &[String], out: &mut Vec<String>| {
        for f in names {
            let f = (lang.field)(f);
            if !has_field(parent, &f) {
                out.push(format!("field {what}.{f}"));
            }
        }
    };

    for ty in &module.types {
        let idx = find(&ty.name, lang.type_kinds, "", &mut out);
        if idx < 0 {
            out.push(format!("type {} ({})", ty.name, ty.kind));
        }
        if ty.kind == "structure" {
            if lang.struct_fields && idx >= 0 {
                fields(idx, &ty.name, &ty.fields, &mut out);
            }
        } else if ty.is_enum {
            if let Some(ec) = lang.enum_ctor {
                for c in &ty.ctors {
                    let n = ec(&ty.name, &c.name);
                    if find(&n, &["constant"], "", &mut out) < 0 {
                        out.push(format!("constant {n}"));
                    }
                }
            }
        } else if let Some(ct) = lang.ctor_type {
            for c in &ty.ctors {
                let n = ct(&ty.name, &c.name);
                let ci = find(&n, lang.type_kinds, &ty.name, &mut out);
                if ci < 0 {
                    out.push(format!("constructor type {n}"));
                    continue;
                }
                if lang.ctor_fields {
                    fields(ci, &n, &c.args, &mut out);
                }
            }
        }
    }
    for f in &module.functions {
        let n = (lang.func)(&f.name, f.private);
        if f.lean_private {
            // `private def` names are mangled (_private_<Module>_0_..._label).
            let plain = (lang.func)(&f.name, false);
            if !find_suffix(&plain, lang.fn_kinds) && !find_suffix(&upper_first(&plain), lang.fn_kinds) {
                out.push(format!("private function *{n}"));
            }
            continue;
        }
        if find(&n, lang.fn_kinds, "", &mut out) < 0 {
            out.push(format!("function {n}"));
        }
    }
    out
}

/// TestLeantoCrossLanguage: every @[leanto] structure, inductive and def
/// shows up in each language's outline under that language's naming
/// convention, with a fitting kind, in the right scope, on a line naming it.
#[test]
fn leanto_cross_language() {
    let mods = modules();
    assert!(mods.len() >= 12, "expected.json: {} modules", mods.len());
    let mut errs = Vec::new();
    for lang in langs() {
        for (name, module) in &mods {
            let path = leanto_dir().join(lang.dir).join(format!("{name}{}", lang.ext));
            let src = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let syms = parse(path.to_str().unwrap(), &src);
            for m in missing(&lang, name, module, &src, &syms) {
                errs.push(format!("{}/{name}: {m}", lang.dir));
            }
        }
    }
    assert!(errs.is_empty(), "{}", errs.join("\n"));
}

/// TestLeantoSpans: every symbol starts on a line naming it, a child lies
/// inside its parent, and a multi-line symbol ends on its closing line.
#[test]
fn leanto_spans() {
    let mut errs = Vec::new();
    let mut n = 0;
    for lang in ["go", "java", "py", "rb", "rs", "ts"] {
        let mut paths: Vec<_> =
            std::fs::read_dir(leanto_dir().join(lang)).unwrap().map(|e| e.unwrap().path()).collect();
        paths.sort();
        for path in paths {
            n += 1;
            let p = path.to_str().unwrap();
            let src = std::fs::read(&path).unwrap();
            let text = String::from_utf8_lossy(&src);
            let lines: Vec<&str> = text.split('\n').collect();
            let syms = parse(p, &src);
            for s in &syms {
                let name = String::from_utf8_lossy(&s.name);
                let (start, end) = (s.start_line as usize, s.end_line as usize);
                if start < 1 || end < start || end > lines.len() || !lines[start - 1].contains(&*name) {
                    errs.push(format!("{p}: {} {name} L{start}-{end}: does not start on a line naming it", s.typ));
                    continue;
                }
                if s.parent_index >= 0 {
                    let par = &syms[s.parent_index as usize];
                    if s.start_line < par.start_line || s.end_line > par.end_line {
                        errs.push(format!(
                            "{p}: {} {name} L{start}-{end} outside its parent {} L{}-{}",
                            s.typ,
                            String::from_utf8_lossy(&par.name),
                            par.start_line,
                            par.end_line
                        ));
                    }
                }
                if end == start || s.typ == "field" {
                    continue;
                }
                let last = lines[end - 1].trim();
                let ok = match lang {
                    "rb" => last.ends_with("end"),
                    "py" => !last.is_empty() && !last.starts_with('#'),
                    _ => last.ends_with('}') || last.ends_with(';') || last.ends_with(')'),
                };
                if !ok {
                    errs.push(format!("{p}: {} {name} L{start}-{end} ends on {last:?}", s.typ));
                }
            }
        }
    }
    assert!(n >= 6 * 12, "only {n} corpus files");
    assert!(errs.is_empty(), "{}", errs.join("\n"));
}
