//! `rnav refs`: every word-bounded occurrence of a name (`find`), with the
//! comment/string classifier from the `refs` crate (crates/refs), loop
//! tags from `loops.rs`, and symbols from the parsers crate.
//! docs/design/commands.md.
//!
//! Byte-identical to the goldens on stdout, stderr and exit code. Paths go
//! through pathrules.rs (Go's filepath rules for the host OS), so this runs
//! natively on Linux, macOS and Windows.
//!
//! Arguments and paths are `bstr`-encoded Strings (the raw bytes, losslessly),
//! decoded where bytes are compared or printed. A symbol starting at line 0
//! (its line index would be -1) ends the run as a runtime panic: its
//! message on stderr, exit 2. No big-stack thread: `run` returns None.
//! (No parser produces such a symbol; the case is kept anyway.)
//!
//! Paths, `--in` and rebasing use files.rs's shared helpers (on pathrules.rs,
//! as files and orient/focus do). The file
//! set is files.rs's: the walk cache's admitted files (index-driven, as
//! `files`), or a walk, narrowed by the index's ContentFilter.
use crate::files::{self, home_rnav_dir, Out};
use crate::loops::{self, Loop};
use crate::pathrules::{self, OS};
use crate::tabwriter::TabWriter;
use crate::textutil::{quote, to_lower, trim_space};
use crate::{index, walk};
use refs::{Class, Occurrence};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// Exit code of an early stop (exit after printing).
struct Exit(i32);

/// A symbol starting at line 0: its line index would be -1, a panic.
pub(crate) struct LineZero;

/// The panic's message, as the goldens pin it (exit 2).
pub(crate) const LINE_ZERO_PANIC: &str = "panic: runtime error: index out of range [-1]\n";

enum Stop {
    Exit(Exit),
    Panic(LineZero),
}

impl From<Exit> for Stop {
    fn from(e: Exit) -> Stop {
        Stop::Exit(e)
    }
}

type R<T> = Result<T, Stop>;

/// `msg` holds `bstr`-encoded paths and arguments among plain text: the raw
/// bytes go out.
fn die(o: &mut Out, msg: impl AsRef<str>, code: i32) -> Stop {
    crate::bstr::put(&mut o.stderr, msg.as_ref());
    Stop::Exit(Exit(code))
}

/// The command: Some((output, exit code)), or None when no big-stack thread
/// can start.
pub fn run(args: Vec<Vec<u8>>) -> Option<(Out, i32)> {
    let sargs: Vec<String> = args.iter().map(|a| crate::bstr::enc(a)).collect();
    // The classifier and the parsers recurse per nesting level, so the
    // command runs on a thread with a 1 GiB stack.
    let t = std::thread::Builder::new().stack_size(crate::extract::PATCH_STACK).spawn(move || {
        let mut o = Out { stdout: Vec::new(), stderr: Vec::new() };
        match run_refs(&sargs, &mut o) {
            Ok(()) => Some((o, 0)),
            Err(Stop::Exit(Exit(c))) => Some((o, c)),
            Err(Stop::Panic(LineZero)) => {
                o.stderr.extend_from_slice(LINE_ZERO_PANIC.as_bytes());
                Some((o, 2))
            }
        }
    });
    t.ok()?.join().ok()?
}

const VALUE_FLAGS: &[&str] = &["--in", "--receiver", "--package", "--import"];
const BOOL_FLAGS: &[&str] = &["--ballot", "--json", "--in-loop", "--syntax", "--aliases"];

/// Rejects flags `refs` does not take.
fn check_flags(args: &[String], o: &mut Out) -> R<()> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            return Ok(());
        } else if VALUE_FLAGS.contains(&a) {
            i += 1;
        } else if BOOL_FLAGS.contains(&a) {
        } else if a.len() > 1 && a.as_bytes()[0] == b'-' {
            let known: Vec<&str> = VALUE_FLAGS.iter().chain(BOOL_FLAGS).copied().collect();
            return Err(die(
                o,
                format!("rnav refs: unknown flag {} (accepts {})\n", quote(&crate::bstr::dec(a)), known.join(", ")),
                2,
            ));
        }
        i += 1;
    }
    Ok(())
}

fn take_flag(args: Vec<String>, flag: &str) -> (Vec<String>, bool) {
    let mut present = false;
    let rest = args
        .into_iter()
        .filter(|a| {
            if a == flag {
                present = true;
                false
            } else {
                true
            }
        })
        .collect();
    (rest, present)
}

fn take_flag_values(args: Vec<String>, flag: &str) -> (Vec<String>, Vec<String>) {
    let mut rest = Vec::new();
    let mut vals = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == flag && i + 1 < args.len() {
            vals.push(args[i + 1].clone());
            i += 2;
            continue;
        }
        rest.push(args[i].clone());
        i += 1;
    }
    (rest, vals)
}

/// One code occurrence with its file.
pub(crate) struct Hit {
    /// filepath.Join(root, rel): the path the walk yields.
    pub(crate) abs: String,
    /// The repo-relative slash path (rel_path of abs).
    pub(crate) rel: String,
    pub(crate) data: Arc<Vec<u8>>,
    pub(crate) occ: Occurrence,
}

/// A parsed file's symbol (the fields refs reads).
pub(crate) struct Sym {
    pub(crate) typ: &'static str,
    pub(crate) name: Vec<u8>,
    pub(crate) start_line: u32,
    pub(crate) end_line: u32,
    start_byte: u32,
    end_byte: u32,
}

/// The symbols of a file by absolute path: stat, then (parseable only) read
/// and parse; any error is "no symbols" (nil), as refs ignores it.
pub(crate) fn parse_file(abs: &str) -> Option<Vec<Sym>> {
    std::fs::metadata(crate::bstr::os(abs)).ok()?;
    if parsers::types::lang_for_path(&OS.to_slash(abs)).is_none() {
        return Some(Vec::new());
    }
    let data = crate::fsx::read(crate::bstr::os(abs)).ok()?;
    Some(parse_snapshot(abs, &data))
}

fn parse_snapshot(abs: &str, data: &[u8]) -> Vec<Sym> {
    crate::extract::parse_symbols(abs, data)
        .into_iter()
        .map(|s| Sym {
            typ: s.typ,
            name: s.name,
            start_line: s.start_line,
            end_line: s.end_line,
            start_byte: s.start_byte,
            end_byte: s.end_byte,
        })
        .collect()
}

/// The per-file caches a refs run builds up (symbols, loops, lines and
/// definition lines), keyed by the absolute path.
#[derive(Default)]
pub(crate) struct Files {
    syms: HashMap<String, Option<Arc<Vec<Sym>>>>,
    loops: HashMap<String, Option<Arc<Vec<Loop>>>>,
    lines: HashMap<String, Arc<Vec<Vec<u8>>>>,
    defs: HashMap<String, Arc<HashMap<usize, &'static str>>>,
}

impl Files {
    /// Use the same bytes for role classification and the batch selection hash.
    pub(crate) fn use_snapshot(&mut self, abs: &str, data: &[u8]) {
        self.syms.insert(abs.to_owned(), Some(Arc::new(parse_snapshot(abs, data))));
    }

    fn symbols(&mut self, abs: &str) -> Option<Arc<Vec<Sym>>> {
        self.syms.entry(abs.to_string()).or_insert_with(|| parse_file(abs).map(Arc::new)).clone()
    }

    /// Derive hints from the same bytes as the hit, without resolving bindings.
    pub(crate) fn syntax(&mut self, h: &Hit, name: &[u8], role: &str) -> serde_json::Value {
        let scope = self
            .symbols(&h.abs)
            .and_then(|syms| enclosing(&syms, h.occ.line).map(|s| String::from_utf8_lossy(&s.name).into_owned()));
        if !matches!(h.occ.class, Class::Code) {
            return serde_json::json!({"kind":"noncode","scope":scope,"receiver":null,"alias":null,"arguments":null});
        }
        let lines = self.file_lines(&h.abs, &h.data);
        let line = &lines[h.occ.line - 1];
        let start = h.occ.col - 1;
        let end = start + name.len();
        let ext = slash_ext(&h.rel).trim_start_matches('.').to_ascii_lowercase();
        let ctx = parsers::occurrence::context(line, start, end, &ext, role);
        let arguments = if ctx.kind == "call" {
            let spaces = line[end..].iter().take_while(|&&c| c == b' ' || c == b'\t').count();
            let open = h.occ.byte + name.len() + spaces;
            parsers::arguments::argument_spans(&h.data, open, &ext)
                .map(|args| args.into_iter().map(|r| [r.start, r.end]).collect::<Vec<_>>())
        } else {
            None
        };
        serde_json::json!({"kind":ctx.kind,"scope":scope,"receiver":ctx.receiver,
            "alias":ctx.alias,"arguments":arguments})
    }

    /// The file split on "\n" (the bytes the scan read).
    fn file_lines(&mut self, abs: &str, data: &[u8]) -> Arc<Vec<Vec<u8>>> {
        self.lines
            .entry(abs.to_string())
            .or_insert_with(|| Arc::new(data.split(|&c| c == b'\n').map(|l| l.to_vec()).collect()))
            .clone()
    }

    /// The lines where a symbol named name is defined, with its role. Err: a
    /// symbol starts at line 0 (a panic).
    pub(crate) fn def_lines(
        &mut self,
        abs: &str,
        data: &[u8],
        name: &[u8],
    ) -> Result<Arc<HashMap<usize, &'static str>>, LineZero> {
        if let Some(d) = self.defs.get(abs) {
            return Ok(d.clone());
        }
        let mut d: HashMap<usize, &'static str> = HashMap::new();
        let syms = self.symbols(abs);
        let ls = self.file_lines(abs, data);
        for s in syms.iter().flat_map(|v| v.iter()) {
            if s.name != name {
                continue;
            }
            let mut ln = s.start_line as usize;
            while ln <= s.end_line as usize && ln <= ls.len() {
                if ln == 0 {
                    return Err(LineZero);
                }
                if contains(&ls[ln - 1], name) {
                    if s.typ != "declared" {
                        d.insert(ln, "def");
                    } else {
                        d.entry(ln).or_insert("decl");
                    }
                    break;
                }
                ln += 1;
            }
        }
        let d = Arc::new(d);
        self.defs.insert(abs.to_string(), d.clone());
        Ok(d)
    }

    /// Parse and loop-analyse every hit file up front, in parallel (pure
    /// per-file work; the row loop then only looks results up).
    fn prefetch(&mut self, code: &[&Hit]) {
        let mut seen = std::collections::HashSet::new();
        let todo: Vec<&Hit> = code.iter().copied().filter(|h| seen.insert(h.abs.as_str())).collect();
        type Pre = (Option<Arc<Vec<Sym>>>, Option<Arc<Vec<Loop>>>);
        let pre: Vec<Pre> = par_big(&todo, |h| {
            let syms = parse_file(&h.abs).map(Arc::new);
            let lp = loops::lang(slash_base(&h.rel).as_bytes()).map(|l| Arc::new(loops::analyze(l, &h.data)));
            (syms, lp)
        });
        for (h, (syms, lp)) in todo.into_iter().zip(pre) {
            self.syms.insert(h.abs.clone(), syms);
            self.loops.insert(h.abs.clone(), lp);
        }
    }

    /// The file's loops, analyzed once.
    fn loops(&mut self, abs: &str, rel: &str, data: &[u8]) -> Option<Arc<Vec<Loop>>> {
        self.loops
            .entry(abs.to_string())
            .or_insert_with(|| loops::lang(slash_base(rel).as_bytes()).map(|l| Arc::new(loops::analyze(l, data))))
            .clone()
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle)
}

pub(crate) fn slash_base(rel: &str) -> &str {
    match rel.rfind('/') {
        Some(i) => &rel[i + 1..],
        None => rel,
    }
}

/// The loop context of one hit.
struct LoopHit {
    kind: String,
    line: i64,
    depth: i64,
}

impl LoopHit {
    /// The ` [in loop: …]` annotation.
    fn tag(&self) -> String {
        let mut s = format!("in loop: {} L{}", self.kind, self.line);
        if self.depth > 1 {
            s += &format!(", {} deep", self.depth);
        }
        format!(" [{}]", s)
    }
}

/// Where a hit is, on its absolute path (ToSlash'd): "test", "view" or "".
/// An ancestor of the repo named test/ or spec/ counts.
pub(crate) fn where_(abs: &str) -> &'static str {
    let f = OS.to_slash(abs);
    if is_test_file(&f)
        || f.starts_with("test/")
        || f.starts_with("spec/")
        || f.contains("/test/")
        || f.contains("/spec/")
        || f.contains("__tests__/")
    {
        return "test";
    }
    match slash_ext(&f) {
        ".erb" | ".haml" | ".slim" | ".html" | ".vue" | ".svelte" | ".hbs" | ".mustache" | ".jinja" | ".j2" => "view",
        _ => "",
    }
}

/// filepath.Ext on a slash path (on Windows `\` is a separator too; the
/// path is ToSlash'd, so it has none).
fn slash_ext(f: &str) -> &str {
    let b = f.as_bytes();
    let mut i = b.len();
    while i > 0 && b[i - 1] != b'/' {
        i -= 1;
        if b[i] == b'.' {
            return &f[i..];
        }
    }
    ""
}

/// Whether a path is a test file by its name.
fn is_test_file(f: &str) -> bool {
    let base = OS.base(f);
    for s in ["_test.rb", "_spec.rb", "_test.go", "_test.py"] {
        if base.ends_with(s) {
            return true;
        }
    }
    if base.starts_with("test_") && base.ends_with(".py") {
        return true;
    }
    base.contains(".test.") || base.contains(".spec.")
}

/// RNAV_RS_REFS_TIMING=1: phase times on stderr (benchmarks only; never
/// set by a test that compares output).
fn mark(what: &str) {
    use std::sync::OnceLock;
    static T0: OnceLock<Option<std::time::Instant>> = OnceLock::new();
    let t0 = T0.get_or_init(|| {
        std::env::var_os("RNAV_RS_REFS_TIMING").is_some_and(|v| v == "1").then(std::time::Instant::now)
    });
    if let Some(t0) = t0 {
        eprintln!("refs timing: {:8.2} ms  {}", t0.elapsed().as_secs_f64() * 1000.0, what);
    }
}

fn run_refs(args: &[String], o: &mut Out) -> R<()> {
    check_flags(args, o)?;
    let cwd = match files::getwd() {
        Ok(c) => c,
        Err(e) => return Err(die(o, format!("rnav refs: getwd: {}\n", e), 1)),
    };
    let cwd = pathrules::path_string(&cwd);
    let root = files::repo_root_str(&cwd);
    let (mut filter, args) =
        crate::selection::Filter::parse(&root, &cwd, args).map_err(|e| die(o, format!("rnav refs: {e}\n"), 2))?;
    let (args, scope) = take_scope(&root, &cwd, args);
    let (args, ballot) = take_flag(args, "--ballot");
    let (args, as_json) = take_flag(args, "--json");
    let (args, syntax) = take_flag(args, "--syntax");
    if syntax && ballot {
        return Err(die(o, "rnav refs: --syntax cannot be combined with --ballot\n", 2));
    }
    let as_json = as_json || syntax;
    let (args, in_loop) = take_flag(args, "--in-loop");
    let mut target = String::new();
    for a in &args {
        if target.is_empty() && !a.starts_with('-') {
            target = a.clone();
        }
    }
    if target.is_empty() {
        return Err(die(o, "rnav refs: needs a target (file:symbol | symbol)\n", 2));
    }
    let target = files::rebase_arg_from(&root, &cwd, &target);
    let mut name = target.clone();
    let mut file_note = String::new();
    let norm_root = pathrules::path_string(&files::normalize_root(&crate::bstr::os(&root)));
    let rnav_dir = home_rnav_dir(&crate::bstr::os(&norm_root));
    mark("start");
    index::ensure_fresh(&crate::bstr::os(&root), &rnav_dir);
    mark("index fresh");
    if let Some(i) = target.rfind(':') {
        name = target[i + 1..].to_string();
        let file = &target[..i];
        if is_file(&OS.join(&[&root, file])) {
            let abs = if OS.is_abs(file) { file.to_string() } else { OS.join(&[&norm_root, file]) };
            let found = parse_file(&abs).is_some_and(|syms| {
                syms.iter().any(|s| {
                    *s.name == *crate::bstr::dec(&name) && s.end_line >= s.start_line && s.end_byte > s.start_byte
                })
            });
            if !found {
                return Err(die(
                    o,
                    format!("rnav refs: no {name} defined in {file} (`rnav focus {file}` outlines it)\n"),
                    1,
                ));
            }
            file_note = format!("  note: these are every lexical {name} in scope, not only uses of {file}'s — refs can't bind a use to its definition; --in narrows, the vote decides\n");
        }
    }
    let name_b = &*crate::bstr::dec(&name);

    // The walk's one error: the root itself cannot be listed (os.ReadDir).
    if let Err(e) = std::fs::read_dir(crate::bstr::os(&root)) {
        return Err(die(o, format!("rnav refs: open {}: {}\n", root, e), 1));
    }
    let norms = files::scope_norms(&root, &scope);
    let keep = |rel: &str| files::in_scope(rel, &scope, &norms) && filter.path(rel);
    let occ = find(&root, &rnav_dir, name_b, &keep);
    mark("found (walk, filter, read, classify)");

    let mut code: Vec<&Hit> = Vec::new();
    let (mut n_comment, mut n_string) = (0usize, 0usize);
    for h in &occ {
        if !filter.accepts(h, name_b) {
            continue;
        }
        match h.occ.class {
            Class::Code => code.push(h),
            Class::Comment => n_comment += 1,
            Class::String => n_string += 1,
        }
    }

    struct Row<'a> {
        h: &'a Hit,
        sym: Vec<u8>,
        role: &'static str,
        where_: &'static str,
        lp: Option<LoopHit>,
    }
    let mut files = Files::default();
    files.prefetch(&code);
    let mut rows: Vec<Row> = Vec::with_capacity(code.len());
    let mut counts: HashMap<&'static str, usize> = HashMap::new();
    let (mut non_def, mut non_def_test, mut n_loop) = (0usize, 0usize, 0usize);
    for h in code.iter().copied() {
        let role = role(&mut files, h, name_b).map_err(Stop::Panic)?;
        let mut r = Row { h, sym: Vec::new(), role, where_: where_(&h.abs), lp: None };
        let decl = r.role == "def" || r.role == "decl";
        if !decl {
            if let Some(ls) = files.loops(&h.abs, &h.rel, &h.data) {
                if let Some((l, d)) = loops::at(&ls, h.occ.line as i64, &[h.occ.col as i64]) {
                    r.lp = Some(LoopHit { kind: l.kind.clone(), line: l.line, depth: d });
                }
            }
        }
        if r.lp.as_ref().is_some_and(|l| l.depth > 0) {
            n_loop += 1;
        } else if in_loop {
            continue;
        }
        if let Some(syms) = files.symbols(&h.abs) {
            if let Some(s) = enclosing(&syms, h.occ.line) {
                r.sym = s.name.clone();
            }
        }
        *counts.entry(r.role).or_default() += 1;
        if !r.where_.is_empty() {
            *counts.entry(r.where_).or_default() += 1;
        }
        if !decl {
            non_def += 1;
            if r.where_ == "test" {
                non_def_test += 1;
            }
        }
        rows.push(r);
    }

    mark("roles, loops, symbols");
    if as_json {
        let j = &mut o.stdout;
        j.extend_from_slice(b"{\"candidates\":[");
        for (i, r) in rows.iter().enumerate() {
            if i > 0 {
                j.push(b',');
            }
            j.extend_from_slice(b"{\"file\":");
            crate::textutil::json_string(j, &crate::bstr::dec(&r.h.rel));
            j.extend_from_slice(format!(",\"line\":{},\"col\":{}", r.h.occ.line, r.h.occ.col).as_bytes());
            if !r.sym.is_empty() {
                j.extend_from_slice(b",\"symbol\":");
                crate::textutil::json_string(j, &r.sym);
            }
            j.extend_from_slice(b",\"role\":");
            crate::textutil::json_string(j, r.role.as_bytes());
            if filter.aliases || filter.import_path.is_some() {
                if let Some((path, explicit)) = filter.import(r.h) {
                    j.extend_from_slice(b",\"import_path\":");
                    crate::textutil::json_string(j, path.as_bytes());
                    j.extend_from_slice(if *explicit {
                        b",\"confidence\":\"explicit\""
                    } else {
                        b",\"confidence\":\"inferred\""
                    });
                }
            }
            if syntax {
                j.extend_from_slice(b",\"syntax\":");
                let detail = files.syntax(r.h, name_b, r.role);
                j.extend_from_slice(detail.to_string().as_bytes());
            }
            if !r.where_.is_empty() {
                j.extend_from_slice(b",\"where\":");
                crate::textutil::json_string(j, r.where_.as_bytes());
            }
            if let Some(l) = &r.lp {
                j.extend_from_slice(b",\"loop\":{");
                let mut parts: Vec<Vec<u8>> = Vec::new();
                if !l.kind.is_empty() {
                    let mut p = b"\"kind\":".to_vec();
                    crate::textutil::json_string(&mut p, l.kind.as_bytes());
                    parts.push(p);
                }
                if l.line != 0 {
                    parts.push(format!("\"line\":{}", l.line).into_bytes());
                }
                if l.depth != 0 {
                    parts.push(format!("\"depth\":{}", l.depth).into_bytes());
                }
                j.extend_from_slice(&parts.join(&b","[..]));
                j.push(b'}');
            }
            j.extend_from_slice(b",\"text\":");
            crate::textutil::json_string(j, &r.h.occ.text);
            j.push(b'}');
        }
        j.extend_from_slice(
            format!("],\"filtered\":{{\"comment\":{},\"string\":{}}},\"name\":", n_comment, n_string).as_bytes(),
        );
        crate::textutil::json_string(j, name_b);
        j.extend_from_slice(b",\"schema\":1}\n");
        return Ok(());
    }

    let mut tw = TabWriter::new();
    for (i, r) in rows.iter().enumerate() {
        let mut addr = crate::bstr::dec(&format!("{}:{}", r.h.rel, r.h.occ.line)).into_owned();
        if !r.sym.is_empty() {
            addr.extend_from_slice(b" [");
            addr.extend_from_slice(&r.sym);
            addr.push(b']');
        }
        if let Some(l) = &r.lp {
            if l.depth > 0 {
                addr.extend_from_slice(l.tag().as_bytes());
            }
        }
        let mut tag = r.role.to_string();
        if filter.aliases || filter.import_path.is_some() {
            if let Some((path, explicit)) = filter.import(r.h) {
                tag.push_str(&format!(",{}={path}", if *explicit { "explicit" } else { "inferred" }));
            }
        }
        if !r.where_.is_empty() {
            tag.push(',');
            tag.push_str(r.where_);
        }
        let mut line = Vec::new();
        if ballot {
            line.extend_from_slice(format!("[{}] ", i).as_bytes());
            line.extend_from_slice(&addr);
            line.extend_from_slice(format!("\tkind=code role={}\n", tag).as_bytes());
            tw.write(&line);
            let mut l2 = b"  ".to_vec();
            l2.extend_from_slice(&r.h.occ.text);
            l2.push(b'\n');
            tw.write(&l2);
        } else {
            line.extend_from_slice(&addr);
            line.push(b'\t');
            line.extend_from_slice(tag.as_bytes());
            line.push(b'\t');
            line.extend_from_slice(&r.h.occ.text);
            line.push(b'\n');
            tw.write(&line);
        }
    }
    o.stdout.extend_from_slice(&tw.finish());
    mark("formatted");
    let c = |k: &str| counts.get(k).copied().unwrap_or(0);
    let decls = if c("decl") > 0 { format!(", {} decl", c("decl")) } else { String::new() };
    crate::bstr::put(
        &mut o.stderr,
        &format!(
            "\n{}: {} code candidates — {} def{}, {} call, {} ref ({} in tests, {} in views); filtered {} comment + {} string by classification\n",
            name,
            rows.len(),
            c("def"),
            decls,
            c("call"),
            c("ref"),
            c("test"),
            c("view"),
            n_comment,
            n_string
        ),
    );
    crate::bstr::put(&mut o.stderr, &file_note);
    if in_loop {
        o.stderr.extend_from_slice(
            format!("  --in-loop: only candidates inside a loop; {} others hidden\n", code.len() - n_loop).as_bytes(),
        );
    } else if n_loop > 0 {
        o.stderr.extend_from_slice(format!("  {} inside a loop (--in-loop shows only those)\n", n_loop).as_bytes());
    }
    if non_def > 0 && non_def == non_def_test && !in_loop {
        crate::bstr::put(&mut o.stderr, &format!("  every non-definition use of {} is in test code\n", name));
    }
    Ok(())
}

/// roler.role: def/decl from the file's symbols, else call when the name is
/// followed by '(' (after blanks), else ref.
pub(crate) fn role(files: &mut Files, h: &Hit, name: &[u8]) -> Result<&'static str, LineZero> {
    if let Some(r) = files.def_lines(&h.abs, &h.data, name)?.get(&h.occ.line) {
        return Ok(r);
    }
    let ls = files.file_lines(&h.abs, &h.data);
    let ln = h.occ.line;
    if ln >= 1 && ln <= ls.len() {
        let line = &ls[ln - 1];
        let at = h.occ.col - 1 + name.len();
        if at <= line.len() {
            let rest = &line[at..];
            let k = rest.iter().take_while(|&&c| c == b' ' || c == b'\t').count();
            if rest[k..].starts_with(b"(") {
                return Ok("call");
            }
        }
    }
    Ok("ref")
}

/// The enclosing symbol: the smallest span holding line (uint32 span
/// arithmetic); the first wins ties.
pub(crate) fn enclosing(syms: &[Sym], line: usize) -> Option<&Sym> {
    let mut best: Option<&Sym> = None;
    for s in syms {
        if s.start_line as usize <= line && line <= s.end_line as usize {
            match best {
                Some(b) if s.end_line.wrapping_sub(s.start_line) >= b.end_line.wrapping_sub(b.start_line) => {}
                _ => best = Some(s),
            }
        }
    }
    best
}

/// Every word-bounded occurrence of name in the files the walk admits and
/// the index cannot rule out (its content filter), read unless binary,
/// classified; ordered class, then path, then line (a stable sort over the
/// walk; within one file, byte order). Files are
/// scanned on a few threads, each with a stack big enough for the
/// classifier's recursion on a walked (≤ 1 MiB) file.
pub(crate) fn find(root: &str, rnav_dir: &Path, name: &[u8], keep: &(dyn Fn(&str) -> bool + Sync)) -> Vec<Hit> {
    let root_p = crate::bstr::os(root);
    // Filtering the files by `--in` before the scan gives the same output as
    // filtering the hits, and reads less.
    let set = files::file_set(&root_p, Some(rnav_dir), keep);
    let short = crate::trigram::short_name(name);
    let tris = short.map_or_else(|| index::query_trigrams(&to_lower(name)), |key| vec![key]);
    let mut warm = false;
    let rels: Vec<String> = index::with_content_filter(rnav_dir, &tris, |pred| {
        warm = short.is_some() && pred.is_none();
        // None: read it whatever its stat; Some: compare the index's stat.
        let lookup = |rel: &str| -> Option<(i64, i64)> {
            match pred?.get(&*crate::bstr::dec(rel)) {
                Some(&(mt, sz, false)) => Some((mt, sz)),
                _ => None,
            }
        };
        match &set {
            Some(set) => set
                .iter()
                .filter(|a| keep(&a.rel) && lookup(&a.rel).is_none_or(|(mt, sz)| mt != a.mtime || sz != a.size as i64))
                .map(|a| a.rel.clone())
                .collect(),
            None => walk::Walker::new(&root_p)
                .collect()
                .into_iter()
                .filter(|rel| {
                    keep(rel)
                        && match lookup(rel) {
                            None => true,
                            Some((mt, sz)) => std::fs::metadata(crate::bstr::join(&root_p, &OS.from_slash(rel)))
                                .map_or(true, |md| index::mtime_nanos(&md) != mt || md.len() as i64 != sz),
                        }
                })
                .collect(),
        }
    });
    mark(&format!("walked and filtered: {} files to read", rels.len()));
    let mut out: Vec<Hit> = par_big(&rels, |rel| {
        let mut v = Vec::new();
        scan_one(root, rel, name, &mut v);
        v
    })
    .into_iter()
    .flatten()
    .collect();
    out.sort_by(|a, b| {
        a.occ
            .class
            .cmp(&b.occ.class)
            .then_with(|| crate::bstr::cmp(&a.abs, &b.abs))
            .then(a.occ.line.cmp(&b.occ.line))
            .then(a.occ.byte.cmp(&b.occ.byte))
    });
    if warm {
        index::warm_short_names(&root_p, rnav_dir);
    }
    out
}

/// `f` over `items` on up to 8 threads with `PARSE_STACK` stacks (the
/// classifier and the parsers recurse per nesting level; walked files are
/// at most 1 MiB), results in item order. Workers share one counter; if none
/// can start, the calling thread (1 GiB stack) does the work.
pub(crate) fn par_big<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let nthreads = walk::num_cpu().clamp(1, 8).min(items.len().max(1));
    let f = &f;
    let mut parts: Vec<(usize, R)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..nthreads)
            .map(|_| {
                let next = &next;
                std::thread::Builder::new().stack_size(crate::extract::PARSE_STACK).spawn_scoped(s, move || {
                    let mut v = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= items.len() {
                            break;
                        }
                        v.push((i, f(&items[i])));
                    }
                    v
                })
            })
            .collect();
        let mut all = Vec::new();
        let mut started = false;
        for j in hs.into_iter().flatten() {
            started = true;
            all.extend(j.join().unwrap_or_default());
        }
        if !started {
            all.extend(items.iter().enumerate().map(|(i, t)| (i, f(t))));
        }
        all
    });
    parts.sort_by_key(|p| p.0);
    parts.into_iter().map(|p| p.1).collect()
}

fn scan_one(root: &str, rel: &str, name: &[u8], v: &mut Vec<Hit>) {
    let abs = OS.join(&[root, &OS.from_slash(rel)]);
    let Ok(data) = crate::fsx::read(crate::bstr::os(&abs)) else { return };
    if walk::is_binary(&data) {
        return;
    }
    let hits = refs::name_occurrences(&data, name);
    if hits.is_empty() {
        return;
    }
    let lg = refs::lang_for_base(slash_base(rel).as_bytes());
    let occ = refs::classify_hits(lg, &data, &hits);
    let data = Arc::new(data);
    for o in occ {
        v.push(Hit { abs: abs.clone(), rel: rel.to_string(), data: data.clone(), occ: o });
    }
}

/// Whether os.Stat succeeds and it is not a directory.
fn is_file(p: &str) -> bool {
    std::fs::metadata(crate::bstr::os(p)).is_ok_and(|m| !m.is_dir())
}

// --------------------------------------------------------- arg helpers
// The shared ones (files.rs, on pathrules.rs) serve files, orient/focus and refs.

/// Every --in value, comma-split, trimmed, rebased, joined.
fn take_scope(root: &str, cwd: &str, args: Vec<String>) -> (Vec<String>, String) {
    let (rest, vals) = take_flag_values(args, "--in");
    let mut scopes: Vec<String> = Vec::new();
    for v in vals {
        for s in v.split(',') {
            let s = trim_space(s.as_bytes());
            if !s.is_empty() {
                let s = std::str::from_utf8(s).expect("a trimmed String stays UTF-8");
                scopes.push(files::rebase_arg_from(root, cwd, s));
            }
        }
    }
    (rest, scopes.join(","))
}

#[cfg(test)]
mod where_cases {
    use super::*;

    #[test]
    fn where_cases() {
        for (f, want) in [
            ("test/models/user_test.rb", "test"),
            ("spec/requests/errors_spec.rb", "test"),
            ("src/__tests__/a.ts", "test"),
            ("app/views/errors/show.html.erb", "view"),
            ("app/controllers/errors_controller.rb", ""),
        ] {
            assert_eq!(where_(f), want, "{f}");
        }
    }
}

#[cfg(test)]
#[path = "refscmd/find_cases.rs"]
mod find_cases;
