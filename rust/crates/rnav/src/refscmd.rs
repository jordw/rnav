//! `rnav refs`, natively: Go's `dispatch.runRefs` (internal/dispatch/refs.go)
//! over `refs.Find` (internal/refs/refs.go), with the classifier from the
//! `refs` crate (rust/crates/refs, classify.go's port), loop tags from
//! `loops.rs`, and symbols from the parsers crate. rust/SPIKE-step3-refs.md.
//!
//! Byte-identical to Go on stdout, stderr and exit code. Paths go through
//! gopath.rs (Go's filepath rules for the host OS), so this runs natively on
//! Linux, macOS and Windows.
//!
//! Hand-offs instead of a lossy answer: an argument, the working directory or
//! a walked path that is not UTF-8, a symbol starting at line 0 (Go indexes
//! line -1 and panics), or no big-stack thread: `run` returns None and
//! main.rs hands the same argv to Go before anything is printed.
//!
//! The helpers below the command (flags, cwd, `--in`, rebasing, the content
//! filter) are Go's dispatch/plan/codeindex helpers as files.rs ports them;
//! they are duplicated here, not shared, while files.rs is being reworked
//! (step 2b). They merge with files.rs's when both have landed.
use crate::files::{home_rnav_dir, Out};
use crate::gocompat::{quote, to_lower, trim_space};
use crate::gopath::{self, OS};
use crate::loops::{self, Loop};
use crate::tabwriter::TabWriter;
use crate::{index, walk};
use refs::{Class, Occurrence};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Exit code of an early stop (Go's os.Exit after printing).
struct Exit(i32);

/// Why the run went to Go.
struct HandOff;

enum Stop {
    Exit(Exit),
    HandOff(HandOff),
}

impl From<Exit> for Stop {
    fn from(e: Exit) -> Stop {
        Stop::Exit(e)
    }
}

type R<T> = Result<T, Stop>;

fn die(o: &mut Out, msg: impl AsRef<[u8]>, code: i32) -> Stop {
    o.stderr.extend_from_slice(msg.as_ref());
    Stop::Exit(Exit(code))
}

/// The command: Some((output, exit code)), or None to hand off to Go.
pub fn run(args: Vec<Vec<u8>>) -> Option<(Out, i32)> {
    // Every argument is UTF-8 or Go answers (names are matched as bytes,
    // and the rebasing works on strings).
    let mut sargs = Vec::with_capacity(args.len());
    for a in args {
        sargs.push(String::from_utf8(a).ok()?);
    }
    // The classifier and the parsers recurse per nesting level: Go's stacks
    // grow to 1 GiB, so the command runs on a thread with that much.
    let t = std::thread::Builder::new().stack_size(crate::extract::PATCH_STACK).spawn(move || {
        let mut o = Out { stdout: Vec::new(), stderr: Vec::new() };
        match run_refs(&sargs, &mut o) {
            Ok(()) => Some((o, 0)),
            Err(Stop::Exit(Exit(c))) => Some((o, c)),
            Err(Stop::HandOff(HandOff)) => None,
        }
    });
    t.ok()?.join().ok()?
}

const VALUE_FLAGS: &[&str] = &["--in"];
const BOOL_FLAGS: &[&str] = &["--ballot", "--json", "--in-loop"];

/// checkCmdFlags("refs", args).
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
                format!("rnav refs: unknown flag {} (accepts {})\n", quote(a.as_bytes()), known.join(", ")),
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
struct Hit {
    /// filepath.Join(root, rel): the path Go's walk yields.
    abs: String,
    /// The repo-relative slash path (relPath of abs).
    rel: String,
    data: Arc<Vec<u8>>,
    occ: Occurrence,
}

/// A parsed file's symbols (ondemand.parseFile's result, the fields refs
/// reads).
struct Sym {
    typ: &'static str,
    name: Vec<u8>,
    start_line: u32,
    end_line: u32,
    start_byte: u32,
    end_byte: u32,
}

/// GetSymbolsByFile on an absolute path: stat, then (Parseable only) read
/// and parse; any error is "no symbols" (nil), as refs ignores it.
fn parse_file(abs: &str) -> Option<Vec<Sym>> {
    std::fs::metadata(abs).ok()?;
    if parsers::types::lang_for_path(&OS.to_slash(abs)).is_none() {
        return Some(Vec::new());
    }
    let data = std::fs::read(abs).ok()?;
    Some(
        crate::extract::parse_symbols(abs, &data)
            .into_iter()
            .map(|s| Sym {
                typ: s.typ,
                name: s.name,
                start_line: s.start_line,
                end_line: s.end_line,
                start_byte: s.start_byte,
                end_byte: s.end_byte,
            })
            .collect(),
    )
}

/// The per-file caches runRefs builds up (roler, loopTagger, the
/// OnDemand parse cache), keyed by the absolute path.
#[derive(Default)]
struct Files {
    syms: HashMap<String, Option<Arc<Vec<Sym>>>>,
    loops: HashMap<String, Option<Arc<Vec<Loop>>>>,
    lines: HashMap<String, Arc<Vec<Vec<u8>>>>,
    defs: HashMap<String, Arc<HashMap<usize, &'static str>>>,
}

impl Files {
    fn symbols(&mut self, abs: &str) -> Option<Arc<Vec<Sym>>> {
        self.syms.entry(abs.to_string()).or_insert_with(|| parse_file(abs).map(Arc::new)).clone()
    }

    /// roler.fileLines: the file split on "\n" (Go re-reads it; the bytes
    /// the scan read are the same file).
    fn file_lines(&mut self, abs: &str, data: &[u8]) -> Arc<Vec<Vec<u8>>> {
        self.lines
            .entry(abs.to_string())
            .or_insert_with(|| Arc::new(data.split(|&c| c == b'\n').map(|l| l.to_vec()).collect()))
            .clone()
    }

    /// roler.defLines. Err: a symbol starts at line 0 (Go panics).
    fn def_lines(&mut self, abs: &str, data: &[u8], name: &[u8]) -> Result<Arc<HashMap<usize, &'static str>>, HandOff> {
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
                    return Err(HandOff);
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

    /// loops.Cache.Get.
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

fn slash_base(rel: &str) -> &str {
    match rel.rfind('/') {
        Some(i) => &rel[i + 1..],
        None => rel,
    }
}

/// The loop context of one hit (dispatch.loopHit).
struct LoopHit {
    kind: String,
    line: i64,
    depth: i64,
}

impl LoopHit {
    /// loopHit.tag.
    fn tag(&self) -> String {
        let mut s = format!("in loop: {} L{}", self.kind, self.line);
        if self.depth > 1 {
            s += &format!(", {} deep", self.depth);
        }
        format!(" [{}]", s)
    }
}

/// dispatch.where on the absolute path Go passes (ToSlash'd): "test",
/// "view" or "". An ancestor of the repo named test/ or spec/ counts, as
/// in Go.
fn where_(abs: &str) -> &'static str {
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

/// dispatch.isTestFile.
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
    let cwd = match gopath::getwd() {
        Ok(c) => c,
        Err(e) => return Err(die(o, format!("rnav refs: getwd: {}\n", gopath::errno_text(&e)), 1)),
    };
    let cwd = cwd.to_str().ok_or(Stop::HandOff(HandOff))?.to_string();
    let root = repo_root(&cwd);
    let (args, scope) = take_scope(&root, &cwd, args.to_vec());
    let (args, ballot) = take_flag(args, "--ballot");
    let (args, as_json) = take_flag(args, "--json");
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
    let target = rebase_arg(&root, &cwd, &target);
    let mut name = target.clone();
    let mut file_note = String::new();
    let norm_root = normalize_root(&root);
    let rnav_dir = home_rnav_dir(Path::new(&norm_root));
    mark("start");
    index::ensure_fresh(Path::new(&root), &rnav_dir);
    mark("index fresh");
    if let Some(i) = target.rfind(':') {
        name = target[i + 1..].to_string();
        let file = &target[..i];
        if is_file(&OS.join(&[&root, file])) {
            let abs = if OS.is_abs(file) { file.to_string() } else { OS.join(&[&norm_root, file]) };
            let found = parse_file(&abs).is_some_and(|syms| {
                syms.iter()
                    .any(|s| s.name == name.as_bytes() && s.end_line >= s.start_line && s.end_byte > s.start_byte)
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
    let name_b = name.as_bytes();

    // RepoFiles' one error: the root itself cannot be listed (os.ReadDir).
    if let Err(e) = std::fs::read_dir(&root) {
        return Err(die(o, format!("rnav refs: open {}: {}\n", root, gopath::errno_text(&e)), 1));
    }
    let occ = find(&root, &rnav_dir, name_b);
    mark("found (walk, filter, read, classify)");
    if walk::non_utf8_seen() {
        return Err(Stop::HandOff(HandOff));
    }

    let mut scope_cache = HashMap::new();
    let mut code: Vec<&Hit> = Vec::new();
    let (mut n_comment, mut n_string) = (0usize, 0usize);
    for h in &occ {
        if !in_scope(&h.rel, &root, &scope, &mut scope_cache) {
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
    let mut rows: Vec<Row> = Vec::with_capacity(code.len());
    let mut counts: HashMap<&'static str, usize> = HashMap::new();
    let (mut non_def, mut non_def_test, mut n_loop) = (0usize, 0usize, 0usize);
    for h in code.iter().copied() {
        let role = role(&mut files, h, name_b).map_err(Stop::HandOff)?;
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
            crate::gocompat::json_string(j, r.h.rel.as_bytes());
            j.extend_from_slice(format!(",\"line\":{},\"col\":{}", r.h.occ.line, r.h.occ.col).as_bytes());
            if !r.sym.is_empty() {
                j.extend_from_slice(b",\"symbol\":");
                crate::gocompat::json_string(j, &r.sym);
            }
            j.extend_from_slice(b",\"role\":");
            crate::gocompat::json_string(j, r.role.as_bytes());
            if !r.where_.is_empty() {
                j.extend_from_slice(b",\"where\":");
                crate::gocompat::json_string(j, r.where_.as_bytes());
            }
            if let Some(l) = &r.lp {
                j.extend_from_slice(b",\"loop\":{");
                let mut parts: Vec<Vec<u8>> = Vec::new();
                if !l.kind.is_empty() {
                    let mut p = b"\"kind\":".to_vec();
                    crate::gocompat::json_string(&mut p, l.kind.as_bytes());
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
            crate::gocompat::json_string(j, &r.h.occ.text);
            j.push(b'}');
        }
        j.extend_from_slice(
            format!("],\"filtered\":{{\"comment\":{},\"string\":{}}},\"name\":", n_comment, n_string).as_bytes(),
        );
        crate::gocompat::json_string(j, name_b);
        j.extend_from_slice(b",\"schema\":1}\n");
        return Ok(());
    }

    let mut tw = TabWriter::new();
    for (i, r) in rows.iter().enumerate() {
        let mut addr = format!("{}:{}", r.h.rel, r.h.occ.line).into_bytes();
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
    o.stderr.extend_from_slice(
        format!(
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
        )
        .as_bytes(),
    );
    o.stderr.extend_from_slice(file_note.as_bytes());
    if in_loop {
        o.stderr.extend_from_slice(
            format!("  --in-loop: only candidates inside a loop; {} others hidden\n", code.len() - n_loop).as_bytes(),
        );
    } else if n_loop > 0 {
        o.stderr.extend_from_slice(format!("  {} inside a loop (--in-loop shows only those)\n", n_loop).as_bytes());
    }
    if non_def > 0 && non_def == non_def_test && !in_loop {
        o.stderr.extend_from_slice(format!("  every non-definition use of {} is in test code\n", name).as_bytes());
    }
    Ok(())
}

/// roler.role: def/decl from the file's symbols, else call when the name is
/// followed by '(' (after blanks), else ref.
fn role(files: &mut Files, h: &Hit, name: &[u8]) -> Result<&'static str, HandOff> {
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

/// dispatch.enclosingSymbol: the smallest span holding line (uint32 span
/// arithmetic, as Go's); the first wins ties.
fn enclosing(syms: &[Sym], line: usize) -> Option<&Sym> {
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

/// refs.Find: every word-bounded occurrence of name in the files the walk
/// admits (RepoFiles) and the index cannot rule out (ContentFilter), read
/// unless binary, classified; ordered class, then path, then line (Go's
/// stable sort over the walk; within one file, byte order). Files are
/// scanned on a few threads, each with a stack big enough for the
/// classifier's recursion on a walked (≤ 1 MiB) file.
fn find(root: &str, rnav_dir: &Path, name: &[u8]) -> Vec<Hit> {
    let root_p = PathBuf::from(root);
    let filter = content_filter(rnav_dir, &root_p, name);
    let rels: Vec<String> =
        walk::Walker::new(&root_p).collect().into_iter().filter(|rel| filter.as_ref().is_none_or(|f| f(rel))).collect();
    mark(&format!("walked and filtered: {} files to read", rels.len()));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let nthreads = walk::num_cpu().clamp(1, 8);
    let mut out: Vec<Hit> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..nthreads)
            .map(|_| {
                let rels = &rels;
                let next = &next;
                std::thread::Builder::new().stack_size(crate::extract::PARSE_STACK).spawn_scoped(s, move || {
                    let mut v = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= rels.len() {
                            break;
                        }
                        scan_one(root, &rels[i], name, &mut v);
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
        // Workers share one counter, so one that started scans every file;
        // if none could start, this thread (1 GiB stack) does.
        if !started {
            for rel in &rels {
                scan_one(root, rel, name, &mut all);
            }
        }
        all
    });
    out.sort_by(|a, b| {
        a.occ
            .class
            .cmp(&b.occ.class)
            .then_with(|| a.abs.as_bytes().cmp(b.abs.as_bytes()))
            .then(a.occ.line.cmp(&b.occ.line))
            .then(a.occ.byte.cmp(&b.occ.byte))
    });
    out
}

fn scan_one(root: &str, rel: &str, name: &[u8], v: &mut Vec<Hit>) {
    let abs = OS.join(&[root, &OS.from_slash(rel)]);
    let Ok(data) = std::fs::read(&abs) else { return };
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

/// isFile: os.Stat succeeds and is not a directory.
fn is_file(p: &str) -> bool {
    std::fs::metadata(p).is_ok_and(|m| !m.is_dir())
}

// ------------------------------------------------- Go's dispatch helpers

/// dispatch.repoRoot: the nearest ancestor holding a .git entry.
fn repo_root(dir: &str) -> String {
    let mut d = dir.to_string();
    loop {
        if std::fs::symlink_metadata(OS.join(&[&d, ".git"])).is_ok() {
            return d;
        }
        let parent = OS.dir(&d);
        if parent == d {
            return dir.to_string();
        }
        d = parent;
    }
}

/// cutAddr: the colon that ends an address's file part, stepping over a
/// drive letter on every OS, as Go does.
fn cut_addr(s: &str) -> Option<(&str, &str)> {
    let b = s.as_bytes();
    let skip = if b.len() >= 3 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') && b[0].is_ascii_alphabetic() {
        2
    } else {
        0
    };
    let i = s[skip..].find(':')?;
    Some((&s[..skip + i], &s[skip + i + 1..]))
}

/// rebaseArgFrom(root, cwd, arg).
fn rebase_arg(root: &str, cwd: &str, arg: &str) -> String {
    let rebase = |p: &str| -> Option<String> {
        let p = OS.from_user(p);
        let abs = if OS.is_abs(&p) { p } else { OS.join(&[cwd, &p]) };
        std::fs::symlink_metadata(&abs).ok()?;
        let r = OS.rpath_rel(root, &abs)?;
        if r == ".." || r.starts_with("../") {
            return None;
        }
        Some(r)
    };
    if arg.is_empty() {
        return arg.to_string();
    }
    if let Some(r) = rebase(arg) {
        return r;
    }
    if let Some((file, rest)) = cut_addr(arg) {
        if !file.is_empty() {
            if let Some(r) = rebase(file) {
                return format!("{}:{}", r, rest);
            }
        }
    }
    arg.to_string()
}

/// takeScope: every --in value, comma-split, trimmed, rebased, joined.
fn take_scope(root: &str, cwd: &str, args: Vec<String>) -> (Vec<String>, String) {
    let (rest, vals) = take_flag_values(args, "--in");
    let mut scopes: Vec<String> = Vec::new();
    for v in vals {
        for s in v.split(',') {
            let s = trim_space(s.as_bytes());
            if !s.is_empty() {
                let s = std::str::from_utf8(s).expect("trimmed UTF-8 stays UTF-8");
                scopes.push(rebase_arg(root, cwd, s));
            }
        }
    }
    (rest, scopes.join(","))
}

/// plan.normScope.
fn norm_scope(root: &str, scope: &str) -> String {
    let mut s = OS.clean(&OS.from_user(scope));
    let abs = if !OS.is_abs(&s) {
        OS.join(&[root, &s])
    } else {
        if let Some(r) = OS.rpath_rel(root, &s) {
            if !r.starts_with("..") {
                s = r;
            }
        }
        s.clone()
    };
    if gopath::lstat_kind(&abs).is_ok_and(|k| k == gopath::LKind::Symlink) {
        if let Some(target) = gopath::eval_symlinks(&abs) {
            let real_root = gopath::eval_symlinks(root).unwrap_or(root.to_string());
            if let Some(r) = OS.rpath_rel(&real_root, &target) {
                if !r.starts_with("..") {
                    s = r;
                }
            }
        }
    }
    let s = OS.to_slash(&s);
    if s == "." {
        return String::new();
    }
    s.trim_end_matches('/').to_string()
}

/// plan.InScope with a repo-relative file.
fn in_scope(rel: &str, root: &str, scope: &str, cache: &mut HashMap<String, String>) -> bool {
    if scope.is_empty() {
        return true;
    }
    if scope.contains(',') {
        return scope.split(',').any(|s| in_scope(rel, root, s, cache));
    }
    let sc = cache.entry(scope.to_string()).or_insert_with(|| norm_scope(root, scope)).clone();
    if sc.is_empty() {
        return true;
    }
    rel == sc || path_base(rel) == sc || rel.ends_with(&format!("/{}", sc)) || rel.starts_with(&format!("{}/", sc))
}

/// path.Base.
fn path_base(p: &str) -> &str {
    let p = p.trim_end_matches('/');
    if p.is_empty() {
        return "/";
    }
    match p.rfind('/') {
        Some(i) => &p[i + 1..],
        None => p,
    }
}

/// ondemand.NormalizeRoot.
fn normalize_root(root: &str) -> String {
    let r = if root.is_empty() { "." } else { root };
    let abs = gopath::abs(r).unwrap_or(r.to_string());
    gopath::eval_symlinks(&abs).map(|p| OS.clean(&p)).unwrap_or_else(|| OS.clean(&abs))
}

type PathFilter<'a> = Box<dyn Fn(&str) -> bool + Sync + 'a>;

/// codeindex.ContentFilter: None when the index cannot narrow (a name
/// under 3 bytes, no index); else a test that is false only for files the
/// index proves lack the name (indexed, unchanged, not a candidate).
fn content_filter<'a>(rnav_dir: &Path, root: &'a Path, pattern: &[u8]) -> Option<PathFilter<'a>> {
    let tris = index::query_trigrams(&to_lower(pattern));
    if tris.is_empty() {
        return None;
    }
    let cands = index::query(rnav_dir, &tris)?;
    let files = index::load_file_table(rnav_dir)?;
    let cand: HashSet<String> = cands.into_iter().collect();
    let indexed: HashMap<String, (i64, i64)> = files.into_iter().map(|f| (f.path, (f.mtime, f.size))).collect();
    Some(Box::new(move |rel: &str| {
        if cand.contains(rel) {
            return true;
        }
        let Some(&(mt, sz)) = indexed.get(rel) else { return true };
        match std::fs::metadata(root.join(OS.from_slash(rel))) {
            Err(_) => true,
            Ok(md) => index::mtime_nanos(&md) != mt || md.len() as i64 != sz,
        }
    }))
}
