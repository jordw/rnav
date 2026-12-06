//! internal/dispatch's verify tests (verify_test.go, verify_effects_test.go,
//! verify_shell_test.go), ported where tests.rs above had not already. The
//! check-command priority (TestVerifyCommand_Priority) reads the process
//! environment, so it is a CLI test: tests/cmd_verify.rs.
use super::*;

struct Dir(String);
impl Dir {
    fn new(tag: &str) -> Dir {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!("rnav-vt-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        // filepath.EvalSymlinks, as Go's tests do (not fs::canonicalize's \\?\ form).
        Dir(crate::gopath::eval_symlinks(&bstr::from_os(d.as_os_str())).unwrap())
    }
    fn write(&self, rel: &str, body: &[u8]) {
        let p = OS.join(&[&self.0, &OS.from_slash(rel)]);
        fs::create_dir_all(OS.dir(&p)).unwrap();
        fs::write(&p, body).unwrap();
    }
    fn touch(&self, rels: &[&str]) {
        for r in rels {
            self.write(r, b"");
        }
    }
    fn git(&self, args: &[&str]) {
        let out = std::process::Command::new("git")
            .args(["-c", "user.email=t@t", "-c", "user.name=t", "-c", "core.autocrlf=false"])
            .args(args)
            .current_dir(&self.0)
            .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .expect("git");
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn take_verify_modes() {
    let mut o = Out { stdout: Vec::new(), stderr: Vec::new() };
    for (args, mode) in [
        (vec!["replace"], Mode::Off),
        (vec!["replace", "--verify"], Mode::All),
        (vec!["--verify=related", "replace"], Mode::Related),
    ] {
        let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let (rest, m) = take_verify(&a, &mut o).ok().unwrap();
        assert_eq!((rest, m), (vec!["replace".to_string()], mode), "{args:?}");
    }
}

#[test]
fn detect_verify_cases() {
    let rails = Dir::new("rails");
    rails.touch(&["bin/rails"]);
    assert!(detect_verify(&rails.0).is_some_and(|d| d.cmd.starts_with("bin/rails test")), "rails");
    rails.write("docker-compose.yml", b"services:\n  web:\n    build: .\n");
    assert!(
        detect_verify(&rails.0).is_some_and(|d| d.cmd.starts_with("docker compose run --rm web bin/rails test")),
        "rails+compose"
    );
    let npm = Dir::new("npm");
    npm.write("package.json", br#"{"scripts":{"test":"vitest run"}}"#);
    assert!(detect_verify(&npm.0).is_some_and(|d| d.cmd.starts_with("npm test --")), "npm");
    let placeholder = Dir::new("ph");
    placeholder.write("package.json", br#"{"scripts":{"test":"echo \"Error: no test specified\" && exit 1"}}"#);
    assert!(detect_verify(&placeholder.0).is_none(), "the npm init placeholder test script is not proposed");
    assert!(detect_verify(&Dir::new("empty").0).is_none(), "empty dir: nothing to detect");
}

#[test]
fn related_tests_cases() {
    let d = Dir::new("rel");
    d.touch(&[
        "test/controllers/errors_controller_test.rb",
        "spec/models/user_spec.rb",
        "web/src/button.test.tsx",
        "pkg/tests_dir/tests/test_util.py",
    ]);
    let changed: Vec<String> = [
        "app/controllers/errors_controller.rb",
        "app/views/errors/show.html.erb",
        "app/models/user.rb",
        "web/src/button.tsx",
        "spec/models/user_spec.rb",
        "app/models/nothing.rb",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(
        related_tests(&d.0, &changed),
        vec!["spec/models/user_spec.rb", "test/controllers/errors_controller_test.rb", "web/src/button.test.tsx"]
    );
}

#[test]
fn go_packages_case() {
    let c: Vec<String> =
        ["main.go", "internal/a/x.go", "internal/a/y_test.go", "README.md"].iter().map(|s| s.to_string()).collect();
    assert_eq!(go_packages(&c), vec![".", "./internal/a"]);
}

#[test]
fn verify_side_effects() {
    let d = Dir::new("fx");
    for (f, body) in [
        ("app/model.rb", "class Model\nend\n"),
        ("db/structure.sql", "CREATE TABLE a;\n"),
        ("lib/formatted.rb", "x = 1\n"),
        ("lib/was_dirty.rb", "y = 1\n"),
        ("lib/restore_me.rb", "z = 1\n"),
    ] {
        d.write(f, body.as_bytes());
    }
    d.git(&["init", "-q"]);
    d.git(&["add", "."]);
    d.git(&["commit", "-qm", "init"]);
    d.write("app/model.rb", b"class Model\n  def a; end\nend\n");
    d.write("lib/was_dirty.rb", b"y = 2\n");
    d.write("lib/restore_me.rb", b"z = 2\n");
    let pre = git_tree_state(&d.0).expect("tree state in a git repo");
    d.write("db/structure.sql", b"CREATE TABLE a;\n-- dumped\n");
    d.write("lib/formatted.rb", b"x = 1 # fmt\n");
    d.git(&["checkout", "--", "lib/restore_me.rb"]);
    d.write("tmp.log", b"log\n");
    let post = git_tree_state(&d.0).unwrap();
    let got: Vec<(String, &str, bool)> =
        diff_tree_state(&pre, &post).into_iter().map(|f| (f.path, f.what, f.tracked)).collect();
    let want: Vec<(String, &str, bool)> = vec![
        ("db/structure.sql".into(), "modified", true),
        ("lib/formatted.rb".into(), "modified", true),
        ("lib/restore_me.rb".into(), "restored", true),
        ("tmp.log".into(), "created", false),
    ];
    assert_eq!(got, want);
}

#[test]
fn generated_why_cases() {
    let d = Dir::new("gen");
    d.touch(&["db/structure.sql", "Gemfile.lock", "app/x.rb", "api/x.pb.go"]);
    d.write("gen.go", b"// Code generated by stringer. DO NOT EDIT.\npackage x\n");
    for (f, want) in [
        ("db/structure.sql", false),
        ("Gemfile.lock", true),
        ("api/x.pb.go", true),
        ("gen.go", true),
        ("app/x.rb", false),
    ] {
        assert_eq!(!generated_why(&OS.join(&[&d.0, &OS.from_slash(f)])).is_empty(), want, "{f}");
    }
}

#[test]
fn parse_failures_cases() {
    let d = Dir::new("pf");
    d.touch(&[
        "test/controllers/errors_controller_test.rb",
        "app/controllers/errors_controller.rb",
        "spec/models/photo_spec.rb",
        "tests/test_api.py",
        "internal/dispatch/dispatch_test.go",
        "internal/other/dispatch_test.go",
        "src/app.ts",
    ]);
    let changed = vec!["internal/dispatch/dispatch.go".to_string()];
    let mut r = FailureResolver::new(&d.0, &changed);
    r.tracked = Some(vec!["internal/dispatch/dispatch_test.go".into(), "internal/other/dispatch_test.go".into()]);
    let out = format!(
        "
Failure:
ErrorsControllerTest#test_JS_error_pages [test/controllers/errors_controller_test.rb:12]:
Expected response to be a <2XX: success>, but was a <500>
    /usr/lib/ruby/3.3.0/minitest/assertions.rb:199:in 'assert'
    app/controllers/errors_controller.rb:7:in 'show'
rails test test/controllers/errors_controller_test.rb:10
rspec ./spec/models/photo_spec.rb:33 # Photo thumbnails
FAILED tests/test_api.py::TestApi::test_get[json] - AssertionError
  File \"{}/tests/test_api.py\", line 41, in test_get
--- FAIL: TestRun (0.00s)
    dispatch_test.go:88: got 1 want 2
src/app.ts(5,3): error TS2322: Type 'string' is not assignable
vendor/bundle/gems/x.rb:3: noise
internal\\dispatch\\dispatch_test.go:90:2: undefined: x
.\\src\\app.ts(6,3): error TS2322
",
        d.0
    );
    let got: Vec<(String, i64, String)> =
        parse_failures(out.as_bytes(), &mut r).into_iter().map(|f| (f.file, f.line, f.sym)).collect();
    let w = |f: &str, l: i64, s: &str| (f.to_string(), l, s.to_string());
    assert_eq!(
        got,
        vec![
            w("test/controllers/errors_controller_test.rb", 12, ""),
            w("app/controllers/errors_controller.rb", 7, ""),
            w("test/controllers/errors_controller_test.rb", 10, ""),
            w("spec/models/photo_spec.rb", 33, ""),
            w("tests/test_api.py", 0, "test_get"),
            w("tests/test_api.py", 41, ""),
            w("internal/dispatch/dispatch_test.go", 88, ""),
            w("src/app.ts", 5, ""),
            w("internal/dispatch/dispatch_test.go", 90, ""),
            w("src/app.ts", 6, ""),
        ]
    );
}

#[test]
fn log_tail_cases() {
    let out = b"a\nb\nc\nd\n";
    assert_eq!(log_tail(out, 10, "x"), out);
    assert_eq!(log_tail(out, 2, "/p"), "… (2 earlier line(s) omitted; full log: /p)\nc\nd\n".as_bytes());
}

/// TestRunSteps: steps run in order, the first failure stops the check with
/// its output kept, and the step after it never runs. (Go runs its own test
/// binary as the portable command; sh stands in here.)
#[cfg(unix)]
#[test]
fn run_steps_stops_at_first_failure() {
    let d = Dir::new("steps");
    let marker = OS.join(&[&d.0, "ran"]);
    let argv = |s: &str| Step::Argv(vec!["sh".into(), "-c".into(), s.into()]);
    let ok = argv("true");
    let bad = argv("echo no-such-flag; exit 3");
    let mark = argv(&format!("touch '{marker}'"));
    let env: Vec<(String, String)> = std::env::vars().collect();
    assert!(run_steps(&d.0, &env, &[ok.clone(), mark.clone()]).1, "ok steps failed");
    assert!(fs::metadata(&marker).is_ok(), "second step did not run");
    fs::remove_file(&marker).unwrap();
    let (out, ok_all) = run_steps(&d.0, &env, &[ok, bad, mark]);
    assert!(!ok_all, "a failing step should fail the check");
    assert!(String::from_utf8_lossy(&out).contains("no-such-flag"), "output of the failing step missing");
    assert!(fs::metadata(&marker).is_err(), "the step after a failure ran");
}

/// scoped_test.go TestShellAddr: an address is shell-quoted only when it
/// needs it.
#[test]
fn shell_addr_cases() {
    for (file, name, want) in [
        ("a/deploy.yml", "jobs.deploy", "a/deploy.yml:jobs.deploy"),
        ("v.erb", "render:shared/nav", "v.erb:render:shared/nav"),
        ("d.yml", "jobs.deploy.steps[Verify rollout]", "'d.yml:jobs.deploy.steps[Verify rollout]'"),
        ("d.yml", "steps[it's]", r"'d.yml:steps[it'\''s]'"),
    ] {
        assert_eq!(shell_addr(file, name), want, "{file} {name}");
    }
}
