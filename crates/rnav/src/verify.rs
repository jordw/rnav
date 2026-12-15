//! `--verify` and `rnav verify`: the check command, the shell it runs in,
//! the side effects it leaves and the failures it reports.
//!
//! # The seam for the commit paths
//!
//! A commit (replace, insert, drop, create, set, rename) uses these in this
//! order:
//!
//! ```ignore
//! let (args, mode) = verify::take_verify(&args, o)?;     // first
//! // ... plan, warn_generated(root, "edited", &files, o), apply the edit ...
//! verify::run_verify(&root, mode, &changed, o)?;          // last
//! ```
//!
//! - `take_verify` strips `--verify`, `--verify=all`, `--verify=related` and
//!   refuses any other `--verify=…` (exit 2).
//! - `run_verify(root, mode, changed, o)`: `root` is the repo root the command
//!   works against (`must_wd`'s), `changed` the files the edit touched
//!   (absolute or root-relative). With `Mode::Off` it does
//!   nothing. Otherwise it **writes `o`'s buffered stdout and stderr out
//!   first** (they appear before the check starts; a check can run for
//!   minutes), then runs the check and appends its report to `o.stderr`. It
//!   returns `Err(Exit(3))` when no check is configured (the edit stays
//!   applied), `Err(Exit(1))` when the check failed, `Ok(())` when it passed.
//!   The caller exits with that code.
//! - `warn_generated(root, verb, files, o)` warns about generated files
//!   ("plan touches" / "edited").
//!
//! Strings are `bstr` strings: a path or an output that is not UTF-8 is kept
//! byte for byte.

use crate::bstr;
use crate::files::{Exit, Out};
use crate::pathrules::{self, OS};
use crate::subproc;
use crate::textutil::{quote, shell_quote, trim_space};
use std::fs;
use std::io::Read;

/// The exit status of a --verify commit with no check to run.
pub const EXIT_UNVERIFIED: i32 = 3;

/// Verify modes, from the flag spelling.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Off,
    All,
    Related,
}

fn emit(o: &mut Out, s: &str) {
    o.stderr.extend_from_slice(&bstr::dec(s));
}

/// Strips --verify / --verify=all / --verify=related.
pub fn take_verify<T: AsRef<[u8]> + Clone>(args: &[T], o: &mut Out) -> Result<(Vec<T>, Mode), Exit> {
    let mut mode = Mode::Off;
    let mut rest = Vec::new();
    for a in args {
        match a.as_ref() {
            b"--verify" | b"--verify=all" => mode = Mode::All,
            b"--verify=related" => mode = Mode::Related,
            x if x.starts_with(b"--verify=") => {
                o.stderr.extend_from_slice(b"rnav: unknown ");
                o.stderr.extend_from_slice(x);
                o.stderr.extend_from_slice(b" (want --verify or --verify=related)\n");
                return Err(Exit(2));
            }
            _ => rest.push(a.clone()),
        }
    }
    Ok((rest, mode))
}

/// os.Stat(p) succeeded.
fn exists(p: &str) -> bool {
    fs::metadata(bstr::os(p)).is_ok()
}

fn is_file(p: &str) -> bool {
    fs::metadata(bstr::os(p)).is_ok_and(|m| !m.is_dir())
}

/// `path` relative to `root`, else `path` itself.
pub fn rel_path(path: &str, root: &str) -> String {
    OS.rpath_rel(root, path).unwrap_or_else(|| path.to_string())
}

/// The configured check as (argv, label): .rnav/verify, else
/// $RNAV_VERIFY_CMD, else `go vet ./...` in a Go module.
fn verify_command(root: &str) -> Option<(Vec<String>, String)> {
    let hook = OS.join(&[root, ".rnav", "verify"]);
    if is_file(&hook) {
        return Some((vec![hook], ".rnav/verify".into()));
    }
    let cmd = std::env::var_os("RNAV_VERIFY_CMD").map(|v| bstr::from_os(&v)).unwrap_or_default();
    let cmd = bstr::enc(trim_space(&bstr::dec(&cmd)));
    if !cmd.is_empty() {
        // Never echo arbitrary command strings, which may contain credentials.
        let label = if cmd == "git diff --check" { "git diff --check" } else { "$RNAV_VERIFY_CMD" };
        return Some((vec!["sh".into(), "-c".into(), cmd], label.into()));
    }
    if exists(&OS.join(&[root, "go.mod"])) {
        return Some((vec!["go".into(), "vet".into(), "./...".into()], "go vet ./...".into()));
    }
    None
}

// ------------------------------------------------------------- the shell

/// One runnable step: an argv, or a line for cmd.exe (Windows).
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Argv(Vec<String>),
    CmdExe(String),
}

type LookPath = Box<dyn Fn(&str) -> Option<String>>;

/// The system's answers for `find_shell`.
struct ShellProbe {
    windows: bool,
    look_path: LookPath,
    git_exec_path: Box<dyn Fn() -> String>,
    exists: Box<dyn Fn(&str) -> bool>,
}

fn system_shell_probe() -> ShellProbe {
    ShellProbe {
        windows: cfg!(windows),
        look_path: Box::new(|n| subproc::look_path(n).ok()),
        git_exec_path: Box::new(|| {
            let wd = pathrules::getwd().map(|p| bstr::from_os(p.as_os_str())).unwrap_or_else(|_| ".".into());
            let argv = vec!["git".to_string(), "--exec-path".to_string()];
            let d =
                subproc::output(&subproc::Spec { argv: &argv, dir: &wd, env: Some(&[]), raw_tail: None, stdin: None });
            if d.err.is_some() {
                return String::new();
            }
            bstr::enc(trim_space(&d.stdout))
        }),
        exists: Box::new(is_file),
    }
}

/// The `sh` to run shell lines with: on PATH, else (Windows) the one
/// shipped with Git for Windows; "" when there is none.
fn find_shell(p: &ShellProbe) -> String {
    if let Some(sh) = (p.look_path)("sh") {
        return sh;
    }
    if !p.windows {
        return String::new();
    }
    let fl = OS;
    let mut roots = Vec::new();
    let ep = (p.git_exec_path)();
    if !ep.is_empty() {
        roots.push(fl.join(&[&fl.from_slash(&ep), "..", "..", ".."]));
    }
    if let Some(git) = (p.look_path)("git") {
        roots.push(fl.join(&[&fl.dir(&git), ".."]));
    }
    for r in &roots {
        for rel in ["bin/sh.exe", "usr/bin/sh.exe"] {
            let c = fl.join(&[r, &fl.from_slash(rel)]);
            if (p.exists)(&c) {
                return c;
            }
        }
    }
    String::new()
}

/// The step that runs `argv` on this platform: on Windows, the hook and
/// `sh -c` lines go through `find_shell`'s sh, else a shell line goes to
/// cmd.exe.
fn platform_argv(argv: &[String], hook: bool, p: &ShellProbe) -> Result<Step, String> {
    if !p.windows {
        return Ok(Step::Argv(argv.to_vec()));
    }
    let is_shell_line = argv.len() == 3 && argv[0] == "sh" && argv[1] == "-c";
    if !hook && !is_shell_line {
        return Ok(Step::Argv(argv.to_vec()));
    }
    let sh = find_shell(p);
    if !sh.is_empty() && hook {
        Ok(Step::Argv(vec![sh, ".rnav/verify".into()]))
    } else if !sh.is_empty() {
        Ok(Step::Argv(vec![sh, "-c".into(), argv[2].clone()]))
    } else if hook {
        Err(".rnav/verify is a shell script and no sh was found: \
             install Git for Windows (it ships Git Bash's sh.exe), or remove .rnav/verify \
             and set RNAV_VERIFY_CMD to a cmd.exe command line"
            .into())
    } else {
        Ok(Step::CmdExe(argv[2].clone()))
    }
}

/// What follows `cmd.exe ` on the command line.
fn cmd_exe_tail(line: &str) -> String {
    format!("/d /s /c \"{line}\"")
}

/// Runs each step in turn in dir, stopping at the first failure; their
/// combined output.
fn run_steps(dir: &str, env: &[(String, String)], steps: &[Step]) -> (Vec<u8>, bool) {
    let mut all = Vec::new();
    for st in steps {
        let (out, err) = match st {
            Step::Argv(argv) => {
                // ["cmd", "/c", line] goes to cmd.exe verbatim.
                if cfg!(windows) && argv.len() == 3 && argv[0] == "cmd" && argv[1] == "/c" {
                    run_cmd_exe(dir, env, &argv[2])
                } else {
                    subproc::combined_output(&subproc::Spec { argv, dir, env: Some(env), raw_tail: None, stdin: None })
                }
            }
            Step::CmdExe(line) => run_cmd_exe(dir, env, line),
        };
        all.extend_from_slice(&out);
        if err.is_some() {
            return (all, false);
        }
    }
    (all, true)
}

fn run_cmd_exe(dir: &str, env: &[(String, String)], line: &str) -> (Vec<u8>, Option<String>) {
    if !cfg!(windows) {
        // Off Windows: the line through sh (never reached).
        let argv = vec!["sh".to_string(), "-c".to_string(), line.to_string()];
        return subproc::combined_output(&subproc::Spec {
            argv: &argv,
            dir,
            env: Some(env),
            raw_tail: None,
            stdin: None,
        });
    }
    let argv = vec!["cmd.exe".to_string()];
    let tail = cmd_exe_tail(line);
    subproc::combined_output(&subproc::Spec { argv: &argv, dir, env: Some(env), raw_tail: Some(&tail), stdin: None })
}

// ------------------------------------------------------------ run_verify

/// Writes what the command has buffered so far, so it appears before the
/// check starts.
fn flush(o: &mut Out) {
    crate::write_out(std::io::stdout(), &o.stdout);
    crate::write_out(std::io::stderr(), &o.stderr);
    o.stdout.clear();
    o.stderr.clear();
}

/// Runs the check after an edit (module doc: the seam).
pub fn run_verify(root: &str, mode: Mode, changed: &[String], o: &mut Out) -> Result<(), Exit> {
    if mode == Mode::Off {
        return Ok(());
    }
    flush(o);
    let Some((argv, mut label)) = verify_command(root) else {
        emit(o, "verify: NOT RUN — the edit is applied but nothing checked it: no build check is configured here.\n");
        if let Some(d) = detect_verify(root) {
            emit(o, &format!("  detected: {}   ({})\n", d.cmd, d.why));
            emit(o, "  confirm:  rnav verify --save          # writes .rnav/verify; --verify runs it from then on\n");
        } else {
            emit(o, "  set one:  rnav verify --save '<build or test command>'   (or export RNAV_VERIFY_CMD)\n");
        }
        return Err(Exit(EXIT_UNVERIFIED));
    };
    let rel: Vec<String> = changed.iter().map(|f| rel_path(f, root)).collect();
    let first = match platform_argv(&argv, label == ".rnav/verify", &system_shell_probe()) {
        Ok(s) => s,
        Err(e) => {
            emit(o, &format!("verify: NOT RUN — the edit is applied but {e}\n"));
            return Err(Exit(1));
        }
    };
    let mut steps = vec![first];
    let mut env = vec![("RNAV_CHANGED_FILES".to_string(), rel.join(" "))];
    if mode == Mode::Related {
        let tests = related_tests(root, &rel);
        env.push(("RNAV_RELATED_TESTS".to_string(), tests.join(" ")));
        if label == "go vet ./..." {
            let pkgs = go_packages(&rel);
            if !pkgs.is_empty() {
                let mut a = vec!["go".to_string(), "test".to_string()];
                a.extend(pkgs.iter().cloned());
                steps.push(Step::Argv(a));
                label = format!("go vet ./... && go test {}", pkgs.join(" "));
            }
        } else if !tests.is_empty() {
            label = format!("{label} (related: {})", tests.join(" "));
        } else {
            label += " (related: no tests mapped from the changed files — full check)";
        }
    }
    let pre = git_tree_state(root);
    let (mut out, ok) = run_steps(root, &env, &steps);
    let mut fx = Vec::new();
    if let Some(pre) = &pre {
        if let Some(post) = git_tree_state(root) {
            fx = diff_tree_state(pre, &post);
        }
    }
    if !ok {
        let fs = parse_failures(&out, &mut FailureResolver::new(root, &rel));
        if !fs.is_empty() {
            let saved = save_verify_log(root, &out);
            out = log_tail(&out, 60, &saved);
        }
        emit(o, &format!("verify: FAILED ({label})\n"));
        o.stderr.extend_from_slice(&out);
        if out.last().is_some_and(|&c| c != b'\n') {
            o.stderr.push(b'\n');
        }
        report_failures(root, &fs, o);
        report_side_effects(root, &fx, o);
        return Err(Exit(1));
    }
    emit(o, &format!("verify: OK ({label})\n"));
    report_side_effects(root, &fx, o);
    Ok(())
}

// --------------------------------------------------------------- detect

struct Detected {
    cmd: String,
    why: String,
}

/// The check this project's files suggest, for `rnav verify --detect`.
fn detect_verify(root: &str) -> Option<Detected> {
    let has = |p: &str| exists(&OS.join(&[root, p]));
    let d = |c: &str, w: &str| Some(Detected { cmd: c.to_string(), why: w.to_string() });
    let tests = " $RNAV_RELATED_TESTS";
    if has("bin/rails") {
        let svc = compose_service(root);
        if !svc.is_empty() {
            return d(
                &format!("docker compose run --rm {svc} bin/rails test{tests}"),
                &format!("bin/rails + a compose file with a '{svc}' service; use `bin/rails test` to run on the host"),
            );
        }
        return d(&format!("bin/rails test{tests}"), "bin/rails present");
    } else if has("Gemfile") && has("spec") {
        return d(&format!("bundle exec rspec{tests}"), "Gemfile + spec/");
    } else if has("package.json") {
        let script = npm_test_script(root);
        if !script.is_empty() {
            let runner = if has("pnpm-lock.yaml") {
                "pnpm test"
            } else if has("yarn.lock") {
                "yarn test"
            } else if has("bun.lockb") || has("bun.lock") {
                "bun run test"
            } else {
                "npm test --"
            };
            return d(&format!("{runner}{tests}"), &format!("package.json test script: {script}"));
        }
        if has("tsconfig.json") {
            return d("npx tsc --noEmit", "tsconfig.json (package.json has no test script)");
        }
    } else if has("Cargo.toml") {
        return d("cargo check --all-targets", "Cargo.toml");
    } else if has("Package.swift") {
        return d("swift build", "Package.swift");
    } else if has("pyproject.toml") || has("pytest.ini") || has("setup.cfg") || has("tox.ini") {
        return d(&format!("python -m pytest -q{tests}"), "Python project config");
    }
    if has("Makefile") && make_has_target(root, "test") {
        return d("make test", "Makefile has a test target");
    }
    None
}

fn read(p: &str) -> Option<Vec<u8>> {
    crate::fsx::read(bstr::os(p)).ok()
}

/// The compose service (`web` or `app`) a Rails test run goes through, ""
/// when no compose file defines one.
fn compose_service(root: &str) -> String {
    for f in ["docker-compose.yml", "docker-compose.yaml", "compose.yml", "compose.yaml"] {
        let Some(data) = read(&OS.join(&[root, f])) else { continue };
        for svc in ["web", "app"] {
            let want = format!("  {svc}:");
            for line in data.split(|&c| c == b'\n') {
                let mut l = line;
                while let [rest @ .., b' ' | b'\r'] = l {
                    l = rest;
                }
                if l == want.as_bytes() {
                    return svc.to_string();
                }
            }
        }
    }
    String::new()
}

/// package.json's scripts.test as json.Unmarshal reads it
/// into struct{ Scripts map[string]string }.
fn npm_test_script(root: &str) -> String {
    let Some(data) = read(&OS.join(&[root, "package.json"])) else { return String::new() };
    let Some(s) = gojson::scripts_test(&data) else { return String::new() };
    let s = bstr::enc(&s);
    if s.contains("no test specified") {
        return String::new();
    }
    s
}

fn make_has_target(root: &str, target: &str) -> bool {
    let Some(data) = read(&OS.join(&[root, "Makefile"])) else { return false };
    let want = format!("{target}:");
    data.split(|&c| c == b'\n').any(|l| l.starts_with(want.as_bytes()))
}

/// path.Ext.
fn slash_ext(p: &str) -> &str {
    for (i, c) in p.bytes().enumerate().rev() {
        if c == b'/' {
            break;
        }
        if c == b'.' {
            return &p[i..];
        }
    }
    ""
}

/// The existing test files related to the changed files, sorted.
fn related_tests(root: &str, changed: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<String> = Vec::new();
    let mut add = |p: String| {
        if seen.contains(&p) {
            return;
        }
        if is_file(&OS.join(&[root, &p])) {
            seen.insert(p.clone());
            out.push(p);
        }
    };
    for f in changed {
        let f = OS.to_slash(f);
        let (dir, base) = (slash_parent(&f), slash_base(&f));
        let ext = slash_ext(&base).to_string();
        let stem = base.strip_suffix(ext.as_str()).unwrap_or(&base).to_string();
        if is_test_file(&f) {
            add(f.clone());
            continue;
        }
        match ext.as_str() {
            ".rb" => {
                for pre in ["app/", "lib/"] {
                    if let Some(rest) = f.strip_prefix(pre) {
                        let rest = rest.strip_suffix(".rb").unwrap_or(rest);
                        if pre == "lib/" {
                            add(format!("test/lib/{rest}_test.rb"));
                            add(format!("spec/lib/{rest}_spec.rb"));
                        }
                        add(format!("test/{rest}_test.rb"));
                        add(format!("spec/{rest}_spec.rb"));
                    }
                }
            }
            ".erb" | ".haml" | ".slim" => {
                if let Some(rest) = dir.strip_prefix("app/views/") {
                    add(format!("test/controllers/{rest}_controller_test.rb"));
                    add(format!("spec/requests/{rest}_spec.rb"));
                    add(format!("spec/controllers/{rest}_controller_spec.rb"));
                }
            }
            ".py" => {
                add(format!("{dir}/test_{base}"));
                add(format!("{dir}/{stem}_test.py"));
                add(format!("tests/test_{base}"));
                add(format!("tests/{dir}/test_{base}"));
                add(format!("test/test_{base}"));
            }
            ".ts" | ".tsx" | ".js" | ".jsx" | ".mjs" | ".cjs" | ".vue" | ".svelte" => {
                for e in [".ts", ".tsx", ".js", ".jsx", ".mjs"] {
                    for kind in [".test", ".spec"] {
                        add(format!("{dir}/{stem}{kind}{e}"));
                        add(format!("{dir}/__tests__/{stem}{kind}{e}"));
                        add(format!("{dir}/__tests__/{stem}{e}"));
                    }
                }
            }
            _ => {}
        }
    }
    out.sort_by(|a, b| bstr::cmp(a, b));
    out
}

fn is_test_file(f: &str) -> bool {
    let base = OS.base(f);
    if ["_test.rb", "_spec.rb", "_test.go", "_test.py"].iter().any(|s| base.ends_with(s)) {
        return true;
    }
    if base.starts_with("test_") && base.ends_with(".py") {
        return true;
    }
    base.contains(".test.") || base.contains(".spec.")
}

/// Parent of a slash path ("a.go" -> ".").
fn slash_parent(p: &str) -> String {
    match p.rfind('/') {
        Some(0) => "/".into(),
        Some(i) => p[..i].to_string(),
        None => ".".into(),
    }
}

/// Last element of a slash path.
fn slash_base(p: &str) -> String {
    p.rsplit('/').next().unwrap_or(p).to_string()
}

/// The Go packages (`./dir`) of the changed .go files, sorted.
fn go_packages(changed: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for f in changed {
        if !f.ends_with(".go") {
            continue;
        }
        let slash = OS.to_slash(f);
        let d = match slash.rfind('/') {
            Some(i) => crate::pathrules::clean(&slash[..i]).replace('\\', "/"),
            None => ".".to_string(),
        };
        let mut p = format!("./{d}");
        if p == "./." {
            p = ".".into();
        }
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out.sort_by(|a, b| bstr::cmp(a, b));
    out
}

// --------------------------------------------------------------- effects

/// Dirty/untracked path → content hash ("" when gone), tracked.
struct TreeState {
    hash: std::collections::HashMap<String, String>,
    tracked: std::collections::HashMap<String, bool>,
}

fn git_plain(root: &str, args: &[&str]) -> Option<Vec<u8>> {
    let mut argv = vec!["git".to_string()];
    argv.extend(args.iter().map(|s| s.to_string()));
    let d = subproc::output(&subproc::Spec { argv: &argv, dir: root, env: None, raw_tail: None, stdin: None });
    if d.err.is_some() {
        return None;
    }
    Some(d.stdout)
}

/// The work tree's state from `git status`; None outside a git repo.
fn git_tree_state(root: &str) -> Option<TreeState> {
    let out = git_plain(root, &["status", "--porcelain=v1", "-z", "--untracked-files=all"])?;
    let top = git_top_level(root);
    // Git expands Windows short paths. At the worktree root porcelain
    // already uses exactly the repository-relative names we need.
    let at_root = cfg!(windows)
        && git_plain(root, &["rev-parse", "--show-prefix"]).is_some_and(|out| trim_space(&out).is_empty());
    let mut st = TreeState { hash: Default::default(), tracked: Default::default() };
    let recs: Vec<&[u8]> = out.split(|&c| c == 0).collect();
    let mut i = 0;
    while i < recs.len() {
        let r = recs[i];
        if r.len() < 4 {
            i += 1;
            continue;
        }
        let (code, p) = (&r[..2], &r[3..]);
        if code[0] == b'R' || code[0] == b'C' {
            i += 1;
        }
        let abs = OS.join(&[&top, &bstr::enc(p)]);
        let rel = if at_root { bstr::enc(p) } else { rel_path(&abs, root) };
        st.hash.insert(rel.clone(), file_hash(&abs));
        st.tracked.insert(rel, code != b"??");
        i += 1;
    }
    Some(st)
}

fn git_top_level(root: &str) -> String {
    match git_plain(root, &["rev-parse", "--show-toplevel"]) {
        Some(out) => OS.clean(&bstr::enc(trim_space(&out))),
        None => root.to_string(),
    }
}

fn file_hash(p: &str) -> String {
    use sha2::Digest;
    match crate::fsx::read(bstr::os(p)) {
        Ok(b) => sha2::Sha256::digest(&b)[..8].iter().map(|b| format!("{b:02x}")).collect(),
        Err(_) => String::new(),
    }
}

struct SideEffect {
    path: String,
    what: &'static str,
    tracked: bool,
}

/// What changed between two tree states.
fn diff_tree_state(before: &TreeState, after: &TreeState) -> Vec<SideEffect> {
    let mut fx = Vec::new();
    for (p, h) in &after.hash {
        let at = after.tracked.get(p).copied().unwrap_or(false);
        match before.hash.get(p) {
            None if !at => fx.push(SideEffect { path: p.clone(), what: "created", tracked: false }),
            None => fx.push(SideEffect { path: p.clone(), what: "modified", tracked: true }),
            Some(old) if old != h && h.is_empty() => {
                fx.push(SideEffect { path: p.clone(), what: "deleted", tracked: at })
            }
            Some(old) if old != h => fx.push(SideEffect { path: p.clone(), what: "modified", tracked: at }),
            Some(_) => {}
        }
    }
    for p in before.hash.keys() {
        if !after.hash.contains_key(p) {
            let bt = before.tracked.get(p).copied().unwrap_or(false);
            fx.push(SideEffect { path: p.clone(), what: if bt { "restored" } else { "deleted" }, tracked: bt });
        }
    }
    // sort.Slice: paths are unique keys, so the order is total.
    fx.sort_by(|a, b| bstr::cmp(&a.path, &b.path));
    fx
}

/// Reports the files the check itself changed.
fn report_side_effects(root: &str, fx: &[SideEffect], o: &mut Out) {
    if fx.is_empty() {
        return;
    }
    let tracked: Vec<&SideEffect> = fx.iter().filter(|f| f.tracked).collect();
    let other: Vec<&SideEffect> = fx.iter().filter(|f| !f.tracked).collect();
    if !tracked.is_empty() {
        emit(
            o,
            &format!(
                "verify: WARNING — the check itself changed {} tracked file(s) — these writes are the check's, not your edit's:\n",
                tracked.len()
            ),
        );
        let mut paths = Vec::new();
        for f in &tracked {
            emit(o, &format!("  {:<8} {}{}\n", f.what, f.path, generated_suffix(root, &f.path)));
            paths.push(bstr::enc(&shell_quote(&bstr::dec(&f.path))));
        }
        emit(o, &format!("  review before committing; to discard: git checkout -- {}\n", paths.join(" ")));
    }
    if !other.is_empty() {
        const MAX: usize = 8;
        emit(o, &format!("verify: note — the check created/removed {} untracked file(s):", other.len()));
        for (i, f) in other.iter().enumerate() {
            if i == MAX {
                emit(o, &format!(" … (+{})", other.len() - MAX));
                break;
            }
            emit(o, &format!(" {}", f.path));
        }
        emit(o, "\n");
    }
}

const GENERATED_NAMES: &[(&str, &str)] = &[
    ("Gemfile.lock", "lock file — change via bundle"),
    ("package-lock.json", "lock file — change via npm"),
    ("npm-shrinkwrap.json", "lock file — change via npm"),
    ("yarn.lock", "lock file — change via yarn"),
    ("pnpm-lock.yaml", "lock file — change via pnpm"),
    ("bun.lockb", "lock file — change via bun"),
    ("go.sum", "checksum file — change via go mod"),
    ("Cargo.lock", "lock file — change via cargo"),
    ("poetry.lock", "lock file — change via poetry"),
    ("Pipfile.lock", "lock file — change via pipenv"),
    ("uv.lock", "lock file — change via uv"),
    ("composer.lock", "lock file — change via composer"),
    ("Podfile.lock", "lock file — change via pod"),
    ("Package.resolved", "lock file — change via swift package"),
    ("flake.lock", "lock file — change via nix flake"),
];

/// Why a file looks generated, "" if it does not.
pub fn generated_why(path: &str) -> String {
    let base = OS.base(path);
    if let Some((_, why)) = GENERATED_NAMES.iter().find(|(n, _)| *n == base) {
        return why.to_string();
    }
    for suf in [".pb.go", "_pb2.py", ".min.js", ".min.css", ".g.dart", ".generated.ts"] {
        if base.ends_with(suf) {
            return format!("generated code ({suf})");
        }
    }
    let Ok(mut f) = crate::fsx::open(bstr::os(path)) else { return String::new() };
    // One read into a 1024-byte buffer.
    let mut head = [0u8; 1024];
    let n = f.read(&mut head).unwrap_or(0);
    let head = &head[..n];
    let has = |pat: &[u8]| head.windows(pat.len()).any(|w| w == pat);
    if has(b"DO NOT EDIT") || has(b"@generated") {
        return "marked generated in its header".into();
    }
    String::new()
}

fn generated_suffix(root: &str, rel: &str) -> String {
    let why = generated_why(&OS.join(&[root, rel]));
    if why.is_empty() {
        String::new()
    } else {
        format!("   ({why})")
    }
}

/// One line per generated file in files (absolute or
/// root-relative); verb is "plan touches" or "edited".
pub fn warn_generated(root: &str, verb: &str, files: &[String], o: &mut Out) {
    let mut seen = std::collections::HashSet::new();
    for f in files {
        let abs = if OS.is_abs(f) { f.clone() } else { OS.join(&[root, f]) };
        if !seen.insert(abs.clone()) {
            continue;
        }
        let why = generated_why(&abs);
        if !why.is_empty() {
            emit(
                o,
                &format!(
                    "warning: {verb} {} — a generated file ({why}); regenerate it with its tool rather than editing by hand\n",
                    rel_path(&abs, root)
                ),
            );
        }
    }
}

// -------------------------------------------------------------- failures

struct Failure {
    file: String,
    line: i64,
    sym: String,
}

struct Regexes {
    file_line: regex::bytes::Regex,
    paren_line: regex::bytes::Regex,
    py_frame: regex::bytes::Regex,
    py_node: regex::bytes::Regex,
}

/// The failure patterns in Go's RE2 meaning: ASCII \w and \d ((?-u)), and
/// \s spelled out as Go's [\t\n\f\r ] (Rust's adds \v).
fn regexes() -> Regexes {
    let c = |p: &str| regex::bytes::Regex::new(p).unwrap();
    Regexes {
        file_line: c(
            r#"(?-u)(?:^|[\t\n\f\r (\[\x60'"=])((?:[A-Za-z]:[\\/])?(?:\.{0,2}[\\/])?[\w@+.-]+(?:[\\/][\w@+.-]+)*\.[A-Za-z][\w]{0,5}):(\d+)"#,
        ),
        paren_line: c(r#"(?-u)(?:^|[\t\n\f\r ])((?:[A-Za-z]:)?[\w@+./\\-]+\.[A-Za-z]{1,5})\((\d+),\d+\)"#),
        py_frame: c(r#"(?-u)File "([^"]+)", line (\d+)"#),
        py_node: c(r#"(?-u)([\w./\\-]+\.py)::([\w:]+)"#),
    }
}

/// strconv.Atoi on \d+: out of range saturates (ParseInt's value with
/// ErrRange, the error ignored).
fn atoi_digits(b: &[u8]) -> i64 {
    let mut v: i64 = 0;
    for &c in b {
        v = match v.checked_mul(10).and_then(|v| v.checked_add((c - b'0') as i64)) {
            Some(v) => v,
            None => return i64::MAX,
        };
    }
    v
}

/// bufio.Scanner lines (ScanLines, 64 KiB buffer growing to 4 MiB): a line
/// of 4 MiB or more stops the scan (ErrTooLong), as in Go.
fn scan_lines(out: &[u8]) -> Vec<&[u8]> {
    const MAX: usize = 4 * 1024 * 1024;
    let mut lines = Vec::new();
    let mut rest = out;
    while !rest.is_empty() {
        let (line, next) = match memchr::memchr(b'\n', rest) {
            Some(i) => (&rest[..i], &rest[i + 1..]),
            None => (rest, &rest[rest.len()..]),
        };
        if line.len() >= MAX {
            break;
        }
        lines.push(line.strip_suffix(b"\r").unwrap_or(line));
        rest = next;
    }
    lines
}

/// The first-party failure locations in a check's output, deduplicated.
fn parse_failures(out: &[u8], resolve: &mut FailureResolver) -> Vec<Failure> {
    let re = regexes();
    let mut fs = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut add = |p: &[u8], line: i64, sym: &[u8], fs: &mut Vec<Failure>| {
        let p: Vec<u8> = p.iter().map(|&c| if c == b'\\' { b'/' } else { c }).collect();
        let rel = resolve.resolve(&bstr::enc(&p));
        if rel.is_empty() {
            return;
        }
        let sym = bstr::enc(sym);
        let key = format!("{rel}:{line}:{sym}");
        if !seen.insert(key) {
            return;
        }
        fs.push(Failure { file: rel, line, sym });
    };
    for ln in scan_lines(out) {
        for m in re.py_node.captures_iter(ln) {
            // strings.Split(m[2], "::"), last part (left-to-right split).
            let parts = &m[2];
            let mut last = 0;
            let mut i = 0;
            while i + 1 < parts.len() {
                if &parts[i..i + 2] == b"::" {
                    last = i + 2;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            add(&m[1], 0, &parts[last..], &mut fs);
        }
        for m in re.py_frame.captures_iter(ln) {
            add(&m[1], atoi_digits(&m[2]), b"", &mut fs);
        }
        for m in re.paren_line.captures_iter(ln) {
            add(&m[1], atoi_digits(&m[2]), b"", &mut fs);
        }
        for m in re.file_line.captures_iter(ln) {
            add(&m[1], atoi_digits(&m[2]), b"", &mut fs);
        }
    }
    fs
}

/// Printed path → repo-relative path, "" when not ours.
struct FailureResolver<'a> {
    root: &'a str,
    changed: &'a [String],
    tracked: Option<Vec<String>>,
    cache: std::collections::HashMap<String, String>,
}

impl<'a> FailureResolver<'a> {
    fn new(root: &'a str, changed: &'a [String]) -> Self {
        FailureResolver { root, changed, tracked: None, cache: Default::default() }
    }

    fn resolve(&mut self, p: &str) -> String {
        if let Some(r) = self.cache.get(p) {
            return r.clone();
        }
        let r = self.resolve_path(p);
        self.cache.insert(p.to_string(), r.clone());
        r
    }

    /// A printed path as a repo-relative path: a file under the root, else
    /// the one tracked file it is a suffix of (ties broken by the changed
    /// files' dirs); "" when third-party or not found.
    fn resolve_path(&mut self, p: &str) -> String {
        let root = self.root;
        let p = p.strip_prefix("./").unwrap_or(p);
        let abs = if OS.is_abs(p) { p.to_string() } else { OS.join(&[root, p]) };
        if is_file(&abs) {
            let rel = rel_path(&abs, root);
            if third_party(&rel) {
                return String::new();
            }
            return rel;
        }
        if OS.is_abs(p) || p.starts_with("../") {
            return String::new();
        }
        if self.tracked.is_none() {
            self.tracked = Some(git_ls_files(root));
        }
        let tracked = self.tracked.as_ref().unwrap();
        let suffix = format!("/{p}");
        let mut hits: Vec<&String> = tracked.iter().filter(|f| *f == p || f.ends_with(&suffix)).collect();
        if hits.len() > 1 {
            hits.retain(|h| self.changed.iter().any(|c| slash_parent(h) == slash_parent(c)));
        }
        if hits.len() != 1 || third_party(hits[0]) {
            return String::new();
        }
        hits[0].clone()
    }
}

fn third_party(rel: &str) -> bool {
    if rel.starts_with("..") {
        return true;
    }
    ["vendor/", "node_modules/", ".bundle/", "site-packages/", "target/", ".venv/"]
        .iter()
        .any(|d| rel.starts_with(d) || rel.contains(&format!("/{d}")))
}

/// `git ls-files` lines (quoted as git quotes them), empty on error.
fn git_ls_files(root: &str) -> Vec<String> {
    match git_plain(root, &["ls-files"]) {
        Some(out) => trim_space(&out).split(|&c| c == b'\n').map(bstr::enc).collect(),
        None => Vec::new(),
    }
}

/// `file:name`, shell-quoted unless it is made of safe characters only.
pub fn shell_addr(file: &str, name: &str) -> String {
    let addr = format!("{file}:{name}");
    let plain = bstr::dec(&addr)
        .iter()
        .all(|&c| matches!(c, b'_' | b'-' | b'.' | b'/' | b':' | b'@' | b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9'));
    if plain {
        return addr;
    }
    format!("'{}'", addr.replace('\'', r"'\''"))
}

/// The smallest symbol of `abs` whose lines contain `line` (the first of
/// equal spans).
fn enclosing_symbol(abs: &str, line: i64) -> Option<Vec<u8>> {
    // Stat, a known language, read, parse.
    fs::metadata(bstr::os(abs)).ok()?;
    parsers::types::lang_for_path(abs)?;
    let src = crate::fsx::read(bstr::os(abs)).ok()?;
    let abs_s = abs.to_string();
    // Parsers recurse: run on a big stack.
    let syms = std::thread::Builder::new()
        .stack_size(crate::extract::PATCH_STACK)
        .spawn(move || crate::extract::parse_symbols(&abs_s, &src))
        .ok()?
        .join()
        .ok()?;
    let mut best: Option<&parsers::SymbolInfo> = None;
    for s in &syms {
        if (s.start_line as i64) <= line && line <= s.end_line as i64 {
            let span = |x: &parsers::SymbolInfo| x.end_line.wrapping_sub(x.start_line);
            if best.is_none_or(|b| span(s) < span(b)) {
                best = Some(s);
            }
        }
    }
    best.map(|s| s.name.clone())
}

/// Line `n` of the file, trimmed (strings.TrimSpace).
fn read_line(abs: &str, n: i64) -> Vec<u8> {
    let Ok(data) = crate::fsx::read(bstr::os(abs)) else { return Vec::new() };
    let lines: Vec<&[u8]> = data.split(|&c| c == b'\n').collect();
    let lo = n.max(1);
    let hi = n.min(lines.len() as i64);
    if lo > hi {
        return Vec::new();
    }
    trim_space(lines[(lo - 1) as usize]).to_vec()
}

/// Reports the failure locations as addresses to focus on.
fn report_failures(root: &str, fs: &[Failure], o: &mut Out) {
    if fs.is_empty() {
        return;
    }
    const MAX: usize = 12;
    // The per-repo rnav dir is created here.
    let _ = crate::files::home_rnav_dir(&bstr::os(root));
    emit(o, &format!("verify: failures point at ({} location(s), first-party only):\n", fs.len()));
    let mut first = String::new();
    for (i, f) in fs.iter().enumerate() {
        if i == MAX {
            emit(o, &format!("  … (+{} more in the log above)\n", fs.len() - MAX));
            break;
        }
        let abs = OS.join(&[root, &f.file]);
        let (addr, mut src) = if f.line > 0 {
            let addr = match enclosing_symbol(&abs, f.line) {
                Some(name) => format!("{}  (line {})", shell_addr(&f.file, &bstr::enc(&name)), f.line),
                None => format!("{}:{}", f.file, f.line),
            };
            (addr, read_line(&abs, f.line))
        } else {
            (shell_addr(&f.file, &f.sym), Vec::new())
        };
        if src.len() > 100 {
            src.truncate(100);
            src.extend_from_slice("…".as_bytes());
        }
        if !src.is_empty() {
            emit(o, &format!("  {addr}\n      "));
            o.stderr.extend_from_slice(&src);
            o.stderr.push(b'\n');
        } else {
            emit(o, &format!("  {addr}\n"));
        }
        if first.is_empty() {
            first = match addr.find("  (line") {
                Some(i) => addr[..i].to_string(),
                None => addr.clone(),
            };
        }
    }
    emit(o, &format!("  next: rnav focus {first}\n"));
}

/// The last `n` lines of the output, after a note of how many were left
/// out and where the full log is.
fn log_tail(out: &[u8], n: usize, saved: &str) -> Vec<u8> {
    let mut lines: Vec<&[u8]> = out.split_inclusive(|&c| c == b'\n').collect();
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    if lines.len() <= n {
        return out.to_vec();
    }
    let mut b =
        bstr::dec(&format!("… ({} earlier line(s) omitted; full log: {})\n", lines.len() - n, saved)).into_owned();
    for l in &lines[lines.len() - n..] {
        b.extend_from_slice(l);
    }
    b
}

/// Saves the full output under the per-repo rnav dir.
fn save_verify_log(root: &str, out: &[u8]) -> String {
    let dir = crate::files::home_rnav_dir(&bstr::os(root));
    let p = dir.join("last-verify.log");
    // os.WriteFile(p, out, 0600): create with 0600, truncate.
    let ok = crate::fsx::create_private(&p, true).and_then(|mut f| std::io::Write::write_all(&mut f, out));
    if ok.is_err() {
        return "(not saved)".into();
    }
    bstr::from_os(p.as_os_str())
}

// ------------------------------------------------------------ rnav verify

/// The nearest dir at or above `dir` holding .git, else `dir`.
fn repo_root(dir: &str) -> String {
    let mut d = dir.to_string();
    loop {
        if fs::symlink_metadata(bstr::os(&OS.join(&[&d, ".git"]))).is_ok() {
            return d;
        }
        let parent = OS.dir(&d);
        if parent == d {
            return dir.to_string();
        }
        d = parent;
    }
}

/// The repo root around the working directory.
pub fn must_wd(cmd: &str, o: &mut Out) -> Result<String, Exit> {
    match pathrules::getwd() {
        Ok(p) => Ok(repo_root(&bstr::from_os(p.as_os_str()))),
        Err(e) => {
            emit(o, &format!("rnav {cmd}: getwd: {}\n", subproc::errno_text(&e)));
            Err(Exit(1))
        }
    }
}

/// Refuses an unknown flag (exit 2), given a command's value and bool flags.
pub fn check_flags(cmd: &str, args: &[String], values: &[&str], bools: &[&str], o: &mut Out) -> Result<(), Exit> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" {
            return Ok(());
        }
        if values.contains(&a) {
            i += 1;
        } else if bools.contains(&a) {
        } else if bstr::dec(a).len() > 1 && a.starts_with('-') {
            let known: Vec<&str> = values.iter().chain(bools.iter()).copied().collect();
            o.stderr.extend_from_slice(format!("rnav {cmd}: unknown flag ").as_bytes());
            o.stderr.extend_from_slice(quote(&bstr::dec(a)).as_bytes());
            emit(o, &format!(" (accepts {})\n", known.join(", ")));
            return Err(Exit(2));
        }
        i += 1;
    }
    Ok(())
}

/// `args` without `flag`, and whether it was there.
pub fn take_flag(args: Vec<String>, flag: &str) -> (Vec<String>, bool) {
    let n = args.len();
    let rest: Vec<String> = args.into_iter().filter(|a| a != flag).collect();
    let present = rest.len() != n;
    (rest, present)
}

/// `rnav verify [--detect | --save [cmd] | --related] [files]`.
pub fn run_verify_cmd(args: Vec<Vec<u8>>, o: &mut Out) -> Result<(), Exit> {
    let args: Vec<String> = args.iter().map(|a| bstr::enc(a)).collect();
    let root = must_wd("verify", o)?;
    let (args, detect) = take_flag(args, "--detect");
    let (args, save) = take_flag(args, "--save");
    if !save {
        check_flags("verify", &args, &[], &["--detect", "--save", "--related"], o)?;
    }
    let (args, related) = take_flag(args, "--related");
    let rest: Vec<String> = args.into_iter().filter(|a| a != "verify").collect();
    if save {
        let mut cmd = rest.join(" ");
        let mut why = "given".to_string();
        if cmd.is_empty() {
            let Some(d) = detect_verify(&root) else {
                emit(o, "rnav verify: nothing detected to save — pass the command: rnav verify --save '<cmd>'\n");
                return Err(Exit(2));
            };
            (cmd, why) = (d.cmd, d.why);
        }
        let script = format!(
            "#!/bin/sh\n\
             # Written by `rnav verify --save` ({why}). rnav runs this after an\n\
             # edit committed with --verify; edit it freely. It sees:\n\
             #   RNAV_CHANGED_FILES  files the edit touched (space-separated)\n\
             #   RNAV_RELATED_TESTS  with --verify=related: tests mapped from them\n\
             #                       (empty otherwise, so the full suite runs)\n\
             set -e\n{cmd}\n"
        );
        let hook = OS.join(&[&root, ".rnav", "verify"]);
        if let Err(e) = atomic_write(&hook, &bstr::dec(&script)) {
            emit(o, &format!("rnav verify: {e}\n"));
            return Err(Exit(1));
        }
        if let Err(e) = chmod(&hook, 0o755) {
            emit(o, &format!("rnav verify: {e}\n"));
            return Err(Exit(1));
        }
        emit(o, &format!("saved .rnav/verify: {cmd}\n"));
        return Ok(());
    }
    if detect {
        let line = match verify_command(&root) {
            Some((_, label)) => format!("configured: {label}\n"),
            None => "configured: none (--verify exits 3, edit applied but unchecked)\n".into(),
        };
        o.stdout.extend_from_slice(&bstr::dec(&line));
        if let Some(d) = detect_verify(&root) {
            o.stdout.extend_from_slice(&bstr::dec(&format!("detected:   {}   ({})\n", d.cmd, d.why)));
        }
        return Ok(());
    }
    run_verify(&root, if related { Mode::Related } else { Mode::All }, &rest, o)
}

/// os.Chmod with Go's error text.
fn chmod(p: &str, mode: u32) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(bstr::os(p), fs::Permissions::from_mode(mode))
            .map_err(|e| format!("chmod {p}: {}", subproc::errno_text(&e)))
    }
    #[cfg(not(unix))]
    {
        // os.Chmod on Windows: only the read-only bit (0200 set: writable).
        let path = bstr::os(p);
        let md = fs::metadata(&path).map_err(|e| format!("chmod {p}: {}", subproc::errno_text(&e)))?;
        let mut perm = md.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(mode & 0o200 == 0);
        fs::set_permissions(&path, perm).map_err(|e| format!("chmod {p}: {}", subproc::errno_text(&e)))
    }
}

/// os.MkdirAll(dir, 0700) with Go's error text.
fn mkdir_all(dir: &str) -> Result<(), String> {
    match fs::metadata(bstr::os(dir)) {
        Ok(m) if m.is_dir() => return Ok(()),
        Ok(_) => return Err(format!("mkdir {dir}: not a directory")),
        Err(_) => {}
    }
    let parent = OS.dir(dir);
    if parent != dir {
        mkdir_all(&parent)?;
    }
    let mut b = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    #[cfg(not(unix))]
    let _ = &mut b;
    let r = b.create(bstr::os(dir));
    if let Err(e) = r {
        if fs::symlink_metadata(bstr::os(dir)).is_ok_and(|m| m.is_dir()) {
            return Ok(());
        }
        return Err(format!("mkdir {dir}: {}", subproc::errno_text(&e)));
    }
    Ok(())
}

/// atomic.WriteFile: a 0600 temp file next to path (os.CreateTemp's
/// `<base>.<random>.tmp`), written, synced, renamed into place; removed on
/// any failure. A kill leaves the old bytes or the new, never a torn file.
pub fn atomic_write(path: &str, body: &[u8]) -> Result<(), String> {
    let dir = OS.dir(path);
    mkdir_all(&dir).map_err(|e| format!("atomic: mkdir {dir}: {e}"))?;
    let base = OS.base(path);
    // os.CreateTemp's joinPath: dir + separator + "<base>.", no Clean (a
    // dir of "." gives "./<base>.<random>.tmp").
    let sep_end = dir.ends_with('/') || (cfg!(windows) && dir.ends_with('\\'));
    let prefix = if sep_end { format!("{dir}{base}.") } else { format!("{dir}{}{base}.", std::path::MAIN_SEPARATOR) };
    let mut seed =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0)
            ^ ((std::process::id() as u64) << 32);
    let mut tries = 0;
    let (tmp, mut f) = loop {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let name = format!("{prefix}{}.tmp", (seed >> 32) as u32);
        match crate::fsx::with_mode(fs::OpenOptions::new().write(true).create_new(true), 0o600).open(bstr::os(&name)) {
            Ok(f) => break (name, f),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && tries < 10000 => tries += 1,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(format!("atomic: create temp in {dir}: createtemp {prefix}*.tmp: file exists"));
            }
            // os.CreateTemp returns OpenFile's own error, the name included.
            Err(e) => return Err(format!("atomic: create temp in {dir}: open {name}: {}", subproc::errno_text(&e))),
        }
    };
    let _ = chmod(&tmp, 0o600);
    let fail = |msg: String| {
        let _ = fs::remove_file(bstr::os(&tmp));
        Err(msg)
    };
    if let Err(e) = std::io::Write::write_all(&mut f, body) {
        drop(f);
        return fail(format!("write {tmp}: {}", subproc::errno_text(&e)));
    }
    if let Err(e) = f.sync_all() {
        drop(f);
        return fail(format!("atomic: sync {tmp}: sync {tmp}: {}", subproc::errno_text(&e)));
    }
    drop(f);
    // os.Rename on Unix refuses a directory as the new name with
    // EEXIST before calling rename(2) (which would say ENOTDIR or EISDIR).
    #[cfg(unix)]
    if fs::symlink_metadata(bstr::os(path)).is_ok_and(|m| m.is_dir()) {
        return fail(format!("atomic: rename {tmp} -> {path}: rename {tmp} {path}: file exists"));
    }
    if let Err(e) = crate::fsx::rename(&bstr::os(&tmp), &bstr::os(path)) {
        return fail(format!("atomic: rename {tmp} -> {path}: rename {tmp} {path}: {}", subproc::errno_text(&e)));
    }
    Ok(())
}

// ------------------------------------------------------------------ json

/// Just enough of encoding/json to read package.json as Go's
/// json.Unmarshal(data, &struct{ Scripts map[string]string }) does: the
/// whole input validated first (a syntax error fails it), "scripts" matched
/// case-insensitively (ſ folds to s), a later duplicate merging into the
/// map, null resetting it, a value of the wrong type failing the whole call.
mod gojson {
    enum V {
        Null,
        Str(Vec<u8>),
        Obj(Vec<(Vec<u8>, V)>),
        Other,
    }

    struct P<'a> {
        b: &'a [u8],
        i: usize,
        depth: usize,
    }

    impl P<'_> {
        fn ws(&mut self) {
            while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\t' | b'\n' | b'\r') {
                self.i += 1;
            }
        }
        fn lit(&mut self, s: &[u8]) -> Option<()> {
            if self.b[self.i..].starts_with(s) {
                self.i += s.len();
                Some(())
            } else {
                None
            }
        }
        fn value(&mut self) -> Option<V> {
            self.ws();
            let c = *self.b.get(self.i)?;
            match c {
                b'{' => {
                    self.depth += 1;
                    if self.depth > 10000 {
                        return None;
                    }
                    self.i += 1;
                    let mut kv = Vec::new();
                    self.ws();
                    if self.b.get(self.i) == Some(&b'}') {
                        self.i += 1;
                        self.depth -= 1;
                        return Some(V::Obj(kv));
                    }
                    loop {
                        self.ws();
                        if self.b.get(self.i) != Some(&b'"') {
                            return None;
                        }
                        let k = self.string()?;
                        self.ws();
                        if self.b.get(self.i) != Some(&b':') {
                            return None;
                        }
                        self.i += 1;
                        let v = self.value()?;
                        kv.push((k, v));
                        self.ws();
                        match self.b.get(self.i)? {
                            b',' => self.i += 1,
                            b'}' => {
                                self.i += 1;
                                self.depth -= 1;
                                return Some(V::Obj(kv));
                            }
                            _ => return None,
                        }
                    }
                }
                b'[' => {
                    self.depth += 1;
                    if self.depth > 10000 {
                        return None;
                    }
                    self.i += 1;
                    self.ws();
                    if self.b.get(self.i) == Some(&b']') {
                        self.i += 1;
                        self.depth -= 1;
                        return Some(V::Other);
                    }
                    loop {
                        self.value()?;
                        self.ws();
                        match self.b.get(self.i)? {
                            b',' => self.i += 1,
                            b']' => {
                                self.i += 1;
                                self.depth -= 1;
                                return Some(V::Other);
                            }
                            _ => return None,
                        }
                    }
                }
                b'"' => Some(V::Str(self.string()?)),
                b't' => self.lit(b"true").map(|_| V::Other),
                b'f' => self.lit(b"false").map(|_| V::Other),
                b'n' => self.lit(b"null").map(|_| V::Null),
                b'-' | b'0'..=b'9' => self.number().map(|_| V::Other),
                _ => None,
            }
        }
        fn number(&mut self) -> Option<()> {
            let b = self.b;
            if b.get(self.i) == Some(&b'-') {
                self.i += 1;
            }
            match b.get(self.i)? {
                b'0' => self.i += 1,
                b'1'..=b'9' => {
                    while b.get(self.i).is_some_and(u8::is_ascii_digit) {
                        self.i += 1;
                    }
                }
                _ => return None,
            }
            if b.get(self.i) == Some(&b'.') {
                self.i += 1;
                if !b.get(self.i).is_some_and(u8::is_ascii_digit) {
                    return None;
                }
                while b.get(self.i).is_some_and(u8::is_ascii_digit) {
                    self.i += 1;
                }
            }
            if matches!(b.get(self.i), Some(b'e' | b'E')) {
                self.i += 1;
                if matches!(b.get(self.i), Some(b'+' | b'-')) {
                    self.i += 1;
                }
                if !b.get(self.i).is_some_and(u8::is_ascii_digit) {
                    return None;
                }
                while b.get(self.i).is_some_and(u8::is_ascii_digit) {
                    self.i += 1;
                }
            }
            Some(())
        }
        fn hex4(&mut self) -> Option<u32> {
            let h = self.b.get(self.i..self.i + 4)?;
            let s = std::str::from_utf8(h).ok()?;
            if !s.bytes().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            self.i += 4;
            u32::from_str_radix(s, 16).ok()
        }
        /// A string literal, unquoted as Go's unquote does (invalid UTF-8 and
        /// lone surrogates become U+FFFD).
        fn string(&mut self) -> Option<Vec<u8>> {
            self.i += 1;
            let mut out = Vec::new();
            let mut buf = [0u8; 4];
            loop {
                let c = *self.b.get(self.i)?;
                match c {
                    b'"' => {
                        self.i += 1;
                        return Some(out);
                    }
                    0..=0x1f => return None,
                    b'\\' => {
                        self.i += 1;
                        let e = *self.b.get(self.i)?;
                        self.i += 1;
                        match e {
                            b'"' | b'\\' | b'/' => out.push(e),
                            b'b' => out.push(8),
                            b'f' => out.push(12),
                            b'n' => out.push(b'\n'),
                            b'r' => out.push(b'\r'),
                            b't' => out.push(b'\t'),
                            b'u' => {
                                let mut r = self.hex4()?;
                                if (0xD800..0xDC00).contains(&r) {
                                    // a pair only if a \uDC00-\uDFFF follows
                                    let save = self.i;
                                    if self.b.get(self.i..self.i + 2) == Some(b"\\u") {
                                        self.i += 2;
                                        match self.hex4() {
                                            Some(r2) if (0xDC00..0xE000).contains(&r2) => {
                                                r = 0x10000 + ((r - 0xD800) << 10) + (r2 - 0xDC00);
                                            }
                                            Some(_) => {
                                                self.i = save;
                                                r = 0xFFFD;
                                            }
                                            None => return None,
                                        }
                                    } else {
                                        r = 0xFFFD;
                                    }
                                } else if (0xDC00..0xE000).contains(&r) {
                                    r = 0xFFFD;
                                }
                                let ch = char::from_u32(r).unwrap_or('\u{FFFD}');
                                out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                            }
                            _ => return None,
                        }
                    }
                    0x80.. => {
                        let (r, w) = crate::textutil::decode_rune(&self.b[self.i..]);
                        match r {
                            Some(_) => out.extend_from_slice(&self.b[self.i..self.i + w]),
                            None => out.extend_from_slice("\u{FFFD}".as_bytes()),
                        }
                        self.i += w;
                    }
                    _ => {
                        out.push(c);
                        self.i += 1;
                    }
                }
            }
        }
    }

    fn is_scripts(k: &[u8]) -> bool {
        // bytes.EqualFold(k, "scripts"): ASCII folding plus ſ (U+017F) ~ s.
        let s = String::from_utf8_lossy(k);
        let mut it = s.chars().map(|c| if c == '\u{17F}' { 's' } else { c.to_ascii_lowercase() });
        "scripts".chars().all(|w| it.next() == Some(w)) && it.next().is_none()
    }

    /// scripts["test"], or None when Unmarshal would fail.
    pub fn scripts_test(data: &[u8]) -> Option<Vec<u8>> {
        let mut p = P { b: data, i: 0, depth: 0 };
        let v = p.value()?;
        p.ws();
        if p.i != data.len() {
            return None;
        }
        let kv = match v {
            V::Obj(kv) => kv,
            V::Null => return Some(Vec::new()),
            _ => return None,
        };
        let mut map: Option<Vec<(Vec<u8>, Vec<u8>)>> = None;
        let mut failed = false;
        for (k, v) in kv {
            if !is_scripts(&k) {
                continue;
            }
            match v {
                V::Null => map = None,
                V::Obj(entries) => {
                    let m = map.get_or_insert_with(Vec::new);
                    for (k2, v2) in entries {
                        let val = match v2 {
                            V::Str(s) => s,
                            V::Null => Vec::new(),
                            _ => {
                                failed = true;
                                continue;
                            }
                        };
                        match m.iter_mut().find(|(k, _)| *k == k2) {
                            Some(e) => e.1 = val,
                            None => m.push((k2, val)),
                        }
                    }
                }
                _ => failed = true,
            }
        }
        if failed {
            return None;
        }
        Some(map.and_then(|m| m.into_iter().find(|(k, _)| k == b"test").map(|(_, v)| v)).unwrap_or_default())
    }

    #[cfg(test)]
    mod tests {
        use super::scripts_test as t;
        #[test]
        fn package_json() {
            assert_eq!(t(br#"{"scripts":{"test":"jest"}}"#).unwrap(), b"jest");
            assert_eq!(t(br#" {"Scripts":{"test":"a"},"SCRIPTS":{"build":"b"}} "#).unwrap(), b"a");
            assert_eq!(t(br#"{"scripts":{"test":"a"},"scripts":null}"#).unwrap(), b"");
            assert!(t(br#"{"scripts":{"test":5}}"#).is_none());
            assert!(t(br#"{"scripts":{"test":"a",}}"#).is_none());
            assert!(t(br#"[1]"#).is_none());
            assert_eq!(t(b"null").unwrap(), b"");
            assert_eq!(t("{\"\u{17F}cripts\":{\"test\":\"x\\u00e9\"}}".as_bytes()).unwrap(), "x\u{e9}".as_bytes());
            assert!(t(br#"{"a":01}"#).is_none());
            assert_eq!(t(br#"{"a":[1,2.5e3,{"b":true}],"scripts":{"test":"\ud800"}}"#).unwrap(), "\u{FFFD}".as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(windows: bool, on_path: &[(&str, &str)], exec_path: &str, files: &[&str]) -> ShellProbe {
        let on: Vec<(String, String)> = on_path.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let files: Vec<String> = files.iter().map(|f| OS.clean(&OS.from_slash(f))).collect();
        let ep = exec_path.to_string();
        ShellProbe {
            windows,
            look_path: Box::new(move |n| on.iter().find(|(a, _)| a == n).map(|(_, b)| OS.from_slash(b))),
            git_exec_path: Box::new(move || ep.clone()),
            exists: Box::new(move |p| files.contains(&OS.clean(p))),
        }
    }

    /// Shell lookup and the argv per platform, the Windows cases with
    /// Windows path rules on any host.
    #[test]
    fn find_shell_and_platform_argv() {
        let g = "/c/Program Files/Git";
        let w = |p: &str| OS.clean(&OS.from_slash(p));
        assert_eq!(find_shell(&probe(true, &[("sh", "/x/sh.exe")], "", &[])), w("/x/sh.exe"));
        let ep = format!("{g}/mingw64/libexec/git-core");
        let both = [format!("{g}/bin/sh.exe"), format!("{g}/usr/bin/sh.exe")];
        let both: Vec<&str> = both.iter().map(String::as_str).collect();
        assert_eq!(find_shell(&probe(true, &[], &ep, &both)), w(&format!("{g}/bin/sh.exe")));
        let arm = format!("{g}/clangarm64/libexec/git-core");
        assert_eq!(find_shell(&probe(true, &[], &arm, &both[1..])), w(&format!("{g}/usr/bin/sh.exe")));
        let gitexe = format!("{g}/cmd/git.exe");
        assert_eq!(find_shell(&probe(true, &[("git", &gitexe)], "", &both[..1])), w(&format!("{g}/bin/sh.exe")));
        assert_eq!(find_shell(&probe(true, &[("git", &gitexe)], &ep, &[])), "");
        assert_eq!(find_shell(&probe(false, &[], &ep, &both)), "");

        let line: Vec<String> = ["sh", "-c", r#"go test ./... && echo "ok""#].iter().map(|s| s.to_string()).collect();
        let with_sh = probe(true, &[("sh", "/git/bin/sh.exe")], "", &[]);
        let no_sh = probe(true, &[], "", &[]);
        let sh = w("/git/bin/sh.exe");
        assert_eq!(platform_argv(&line, false, &probe(false, &[], "", &[])).unwrap(), Step::Argv(line.clone()));
        assert_eq!(
            platform_argv(&line, false, &with_sh).unwrap(),
            Step::Argv(vec![sh.clone(), "-c".into(), line[2].clone()])
        );
        assert_eq!(platform_argv(&line, false, &no_sh).unwrap(), Step::CmdExe(line[2].clone()));
        let hook = vec![r"repo\.rnav\verify".to_string()];
        assert_eq!(platform_argv(&hook, true, &with_sh).unwrap(), Step::Argv(vec![sh, ".rnav/verify".into()]));
        assert!(platform_argv(&hook, true, &no_sh).unwrap_err().contains("Git for Windows"));
        let vet: Vec<String> = ["go", "vet", "./..."].iter().map(|s| s.to_string()).collect();
        assert_eq!(platform_argv(&vet, false, &no_sh).unwrap(), Step::Argv(vet.clone()));
        assert_eq!(
            format!("cmd.exe {}", cmd_exe_tail(r#"go test ./... && echo "a b""#)),
            r#"cmd.exe /d /s /c "go test ./... && echo "a b"""#
        );
    }

    #[test]
    fn scanner_and_failures() {
        let long = vec![b'x'; 4 * 1024 * 1024];
        let mut out = b"a.go:1\r\n".to_vec();
        out.extend_from_slice(&long);
        out.extend_from_slice(b"\nb.go:2\n");
        assert_eq!(scan_lines(&out), vec![&b"a.go:1"[..]]);
        assert_eq!(atoi_digits(b"0099999999999999999999"), i64::MAX);
        assert_eq!(atoi_digits(b"007"), 7);
        let mut lt = Vec::new();
        for i in 0..70 {
            lt.extend_from_slice(format!("l{i}\n").as_bytes());
        }
        let t = log_tail(&lt, 60, "X");
        assert!(t.starts_with("… (10 earlier line(s) omitted; full log: X)\nl10\n".as_bytes()));
    }

    /// The seam for the commit paths: take_verify and warn_generated.
    #[test]
    fn take_verify_and_warn_generated() {
        let mut o = Out { stdout: Vec::new(), stderr: Vec::new() };
        let a: Vec<&[u8]> = vec![b"replace", b"--verify=related", b"--in", b"x.go"];
        let (rest, mode) = take_verify(&a, &mut o).ok().unwrap();
        assert_eq!((rest.len(), mode), (3, Mode::Related));
        let a: Vec<String> = vec!["--verify".into(), "--verify=all".into()];
        assert_eq!(take_verify(&a, &mut o).ok().unwrap().1, Mode::All);
        let a: Vec<String> = vec!["--verify=x".into()];
        assert!(matches!(take_verify(&a, &mut o), Err(Exit(2))));
        assert_eq!(o.stderr, b"rnav: unknown --verify=x (want --verify or --verify=related)\n");

        let dir = std::env::temp_dir().join(format!("rnav-verify-gen-{}", std::process::id()));
        let _ = fs::create_dir_all(dir.join("sub"));
        fs::write(dir.join("sub/gen.go"), b"// Code generated. DO NOT EDIT.\npackage x\n").unwrap();
        fs::write(dir.join("plain.go"), b"package x\n").unwrap();
        let root = bstr::from_os(dir.as_os_str());
        let mut o = Out { stdout: Vec::new(), stderr: Vec::new() };
        let abs = OS.join(&[&root, "sub", "gen.go"]);
        warn_generated(&root, "edited", &["go.sum".into(), "sub/gen.go".into(), abs, "plain.go".into()], &mut o);
        assert_eq!(
            String::from_utf8(o.stderr).unwrap(),
            "warning: edited go.sum — a generated file (checksum file — change via go mod); regenerate it with its tool rather than editing by hand\n\
             warning: edited sub/gen.go — a generated file (marked generated in its header); regenerate it with its tool rather than editing by hand\n"
        );
        assert_eq!(generated_why("x/y.pb.go"), "generated code (.pb.go)");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn related_and_packages() {
        assert_eq!(go_packages(&["a.go".into(), "x/b.go".into(), "x/c.go".into(), "r.rb".into()]), vec![".", "./x"]);
        assert!(is_test_file("a/b_test.go") && is_test_file("x.spec.ts") && !is_test_file("a.go"));
        assert_eq!(slash_ext("a.b/c"), "");
        assert_eq!(slash_ext("a/c.tar.gz"), ".gz");
        assert_eq!(shell_addr("a/b.go", "F"), "a/b.go:F");
        assert_eq!(shell_addr("a.yml", "jobs.x[it's]"), r"'a.yml:jobs.x[it'\''s]'");
    }

    /// atomic_write: the body lands, a missing
    /// parent is created, nothing but the target is left beside it, a name
    /// with spaces works, and concurrent writers never interleave.
    #[test]
    fn atomic_write_like_go() {
        let dir = std::env::temp_dir().join(format!("rnav-atomic-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let d = bstr::from_os(dir.as_os_str());
        let only = |name: &str| {
            let names: Vec<String> =
                fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            assert_eq!(names, vec![name.to_string()], "leftover files");
        };
        let p = OS.join(&[&d, "out.bin"]);
        atomic_write(&p, b"hello world").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"hello world");
        only("out.bin");

        let a = vec![b'A'; 256 << 10];
        let b = vec![b'B'; 256 << 10];
        std::thread::scope(|sc| {
            for _ in 0..20 {
                sc.spawn(|| atomic_write(&p, &a).unwrap());
                sc.spawn(|| atomic_write(&p, &b).unwrap());
            }
        });
        let got = fs::read(&p).unwrap();
        assert!(got == a || got == b, "final file is a mix of both writes");
        only("out.bin");
        fs::remove_file(&p).unwrap();

        let sp = OS.join(&[&d, "has spaces.bin"]);
        atomic_write(&sp, b"ok").unwrap();
        assert_eq!(fs::read(&sp).unwrap(), b"ok");

        let deep = OS.join(&[&d, "a", "b", "out.bin"]);
        atomic_write(&deep, b"x").unwrap();
        assert_eq!(fs::read(&deep).unwrap(), b"x");
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
#[path = "verify_tests.rs"]
mod cases;
