package dispatch

import (
	"encoding/json"
	"fmt"
	"os"
	"path"
	"path/filepath"
	"sort"
	"strings"

	"github.com/jordw/rnav/internal/atomic"
)

// exitUnverified is the exit status of a --verify commit that applied its edit
// but had no build check to run. It is deliberately non-zero: "verified" and
// "nothing checked it" must not look the same to an agent reading $?. The edit
// itself is on disk — re-running the commit would find nothing to change.
const exitUnverified = 3

// Verify modes, from the flag spelling: --verify runs the configured check;
// --verify=related also narrows it to the tests mapped from the changed files.
const (
	verifyOff     = ""
	verifyAll     = "all"
	verifyRelated = "related"
)

// takeVerify strips --verify / --verify=all / --verify=related from args and
// returns the mode (verifyOff when absent).
func takeVerify(args []string) ([]string, string) {
	mode := verifyOff
	rest := args[:0:0]
	for _, a := range args {
		switch a {
		case "--verify", "--verify=all":
			mode = verifyAll
		case "--verify=related":
			mode = verifyRelated
		default:
			if strings.HasPrefix(a, "--verify=") {
				fmt.Fprintf(os.Stderr, "rnav: unknown %s (want --verify or --verify=related)\n", a)
				os.Exit(2)
			}
			rest = append(rest, a)
		}
	}
	return rest, mode
}

// verifyCommand decides what `--verify` runs — the cheapest real correctness
// signal after a splice (docs/history.md §5, the build-based oracle of §12.0) — in
// priority order:
//  1. a project hook `.rnav/verify` (executable script) — the durable per-repo
//     answer, works for any toolchain (xcodebuild, swift build, cargo, make…);
//     `rnav verify --save` writes one;
//  2. $RNAV_VERIFY_CMD — a per-invocation override, run via `sh -c` (on
//     Windows: Git Bash's sh when found, else `cmd /c`; see platformArgv);
//  3. `go vet ./...` — the built-in default for a Go module. vet, not `go
//     build`, because a rename routinely touches _test.go files, which `go
//     build` does NOT compile — vet type-checks tests too.
//
// It returns the argv, a human label, and ok=false when none applies. Anything
// else is only *detected* (detectVerify) and proposed, never run unasked: a test
// suite can be slow or have side effects. getenv is injected for testing.
func verifyCommand(root string, getenv func(string) string) (argv []string, label string, ok bool) {
	hook := filepath.Join(root, ".rnav", "verify")
	if fi, err := os.Stat(hook); err == nil && !fi.IsDir() {
		return []string{hook}, ".rnav/verify", true
	}
	if cmd := strings.TrimSpace(getenv("RNAV_VERIFY_CMD")); cmd != "" {
		return []string{"sh", "-c", cmd}, "$RNAV_VERIFY_CMD", true
	}
	if _, err := os.Stat(filepath.Join(root, "go.mod")); err == nil {
		return []string{"go", "vet", "./..."}, "go vet ./...", true
	}
	return nil, "", false
}

// runVerify runs the build check after an edit. The check sees the edit through
// its environment:
//
//	RNAV_CHANGED_FILES  space-separated repo-relative files the edit touched
//	RNAV_RELATED_TESTS  (--verify=related) existing test files mapped from them
//
// A saved .rnav/verify expands $RNAV_RELATED_TESTS after its test command, so it
// runs just those tests when set and the whole suite when empty.
func runVerify(root, mode string, changed []string) {
	if mode == verifyOff {
		return
	}
	argv, label, ok := verifyCommand(root, os.Getenv)
	if !ok {
		fmt.Fprintln(os.Stderr, "verify: NOT RUN — the edit is applied but nothing checked it: no build check is configured here.")
		if d, ok := detectVerify(root); ok {
			fmt.Fprintf(os.Stderr, "  detected: %s   (%s)\n", d.cmd, d.why)
			fmt.Fprintf(os.Stderr, "  confirm:  rnav verify --save          # writes .rnav/verify; --verify runs it from then on\n")
		} else {
			fmt.Fprintln(os.Stderr, "  set one:  rnav verify --save '<build or test command>'   (or export RNAV_VERIFY_CMD)")
		}
		os.Exit(exitUnverified)
	}
	rel := make([]string, len(changed))
	for i, f := range changed {
		rel[i] = relPath(f, root)
	}
	first, err := platformArgv(argv, label == ".rnav/verify", systemShellProbe())
	if err != nil {
		fmt.Fprintf(os.Stderr, "verify: NOT RUN — the edit is applied but %v\n", err)
		os.Exit(1)
	}
	steps := [][]string{first}
	env := append(os.Environ(), "RNAV_CHANGED_FILES="+strings.Join(rel, " "))
	if mode == verifyRelated {
		tests := relatedTests(root, rel)
		env = append(env, "RNAV_RELATED_TESTS="+strings.Join(tests, " "))
		switch {
		case label == "go vet ./...":
			// The built-in Go check: vet everything (fast, and catches a broken
			// caller in another package), then test only the changed packages.
			// Two steps rather than a shell line, so no sh is needed.
			if pkgs := goPackages(rel); len(pkgs) > 0 {
				steps = append(steps, append([]string{"go", "test"}, pkgs...))
				label = "go vet ./... && go test " + strings.Join(pkgs, " ")
			}
		case len(tests) > 0:
			label += " (related: " + strings.Join(tests, " ") + ")"
		default:
			label += " (related: no tests mapped from the changed files — full check)"
		}
	}
	// Snapshot the working tree around the check: builds, schema dumps and
	// formatters write files, and those writes must not ride into a commit unseen.
	pre, git := gitTreeState(root)
	out, err := runSteps(root, env, steps)
	var fx []sideEffect
	if git {
		if post, ok := gitTreeState(root); ok {
			fx = diffTreeState(pre, post)
		}
	}
	if err != nil {
		fs := parseFailures(out, failureResolver(root, rel))
		if len(fs) > 0 {
			// The addresses carry the signal; keep the log's tail for the message.
			out = logTail(out, 60, saveVerifyLog(root, out))
		}
		fmt.Fprintf(os.Stderr, "verify: FAILED (%s)\n%s", label, out)
		if len(out) > 0 && out[len(out)-1] != '\n' {
			fmt.Fprintln(os.Stderr)
		}
		reportFailures(root, fs)
		reportSideEffects(root, fx)
		os.Exit(1)
	}
	fmt.Fprintf(os.Stderr, "verify: OK (%s)\n", label)
	reportSideEffects(root, fx)
}

// runSteps runs each argv in turn in dir, stopping at the first failure, and
// returns their combined output.
func runSteps(dir string, env []string, steps [][]string) ([]byte, error) {
	var all []byte
	for _, argv := range steps {
		c := checkCmd(argv)
		c.Dir = dir
		c.Env = env
		out, err := c.CombinedOutput()
		all = append(all, out...)
		if err != nil {
			return all, err
		}
	}
	return all, nil
}

// detected is a proposed build check: the command and the evidence for it.
type detected struct {
	cmd string // the check, with $RNAV_RELATED_TESTS where the runner takes files
	why string
}

// detectVerify proposes a build check from the project's layout. It is a
// suggestion for `rnav verify --save`, never run on its own.
func detectVerify(root string) (detected, bool) {
	has := func(p string) bool { _, err := os.Stat(filepath.Join(root, p)); return err == nil }
	tests := " $RNAV_RELATED_TESTS"
	switch {
	case has("bin/rails"):
		if svc := composeService(root); svc != "" {
			return detected{"docker compose run --rm " + svc + " bin/rails test" + tests,
				"bin/rails + a compose file with a '" + svc + "' service; use `bin/rails test` to run on the host"}, true
		}
		return detected{"bin/rails test" + tests, "bin/rails present"}, true
	case has("Gemfile") && has("spec"):
		return detected{"bundle exec rspec" + tests, "Gemfile + spec/"}, true
	case has("package.json"):
		if script := npmTestScript(root); script != "" {
			runner := "npm test --"
			switch {
			case has("pnpm-lock.yaml"):
				runner = "pnpm test"
			case has("yarn.lock"):
				runner = "yarn test"
			case has("bun.lockb") || has("bun.lock"):
				runner = "bun run test"
			}
			return detected{runner + tests, "package.json test script: " + script}, true
		}
		if has("tsconfig.json") {
			return detected{"npx tsc --noEmit", "tsconfig.json (package.json has no test script)"}, true
		}
	case has("Cargo.toml"):
		return detected{"cargo check --all-targets", "Cargo.toml"}, true
	case has("Package.swift"):
		return detected{"swift build", "Package.swift"}, true
	case has("pyproject.toml") || has("pytest.ini") || has("setup.cfg") || has("tox.ini"):
		return detected{"python -m pytest -q" + tests, "Python project config"}, true
	}
	if has("Makefile") && makeHasTarget(root, "test") {
		return detected{"make test", "Makefile has a test target"}, true
	}
	return detected{}, false
}

// composeService returns the app service of a docker compose file ("web" or
// "app"), or "" when there is no compose file or neither service is defined.
func composeService(root string) string {
	for _, f := range []string{"docker-compose.yml", "docker-compose.yaml", "compose.yml", "compose.yaml"} {
		data, err := os.ReadFile(filepath.Join(root, f))
		if err != nil {
			continue
		}
		for _, svc := range []string{"web", "app"} {
			for _, line := range strings.Split(string(data), "\n") {
				if strings.TrimRight(line, " \r") == "  "+svc+":" {
					return svc
				}
			}
		}
	}
	return ""
}

// npmTestScript returns package.json's scripts.test, or "" when absent or the
// `npm init` placeholder that only fails.
func npmTestScript(root string) string {
	data, err := os.ReadFile(filepath.Join(root, "package.json"))
	if err != nil {
		return ""
	}
	var pkg struct {
		Scripts map[string]string `json:"scripts"`
	}
	if json.Unmarshal(data, &pkg) != nil {
		return ""
	}
	s := pkg.Scripts["test"]
	if strings.Contains(s, "no test specified") {
		return ""
	}
	return s
}

func makeHasTarget(root, target string) bool {
	data, err := os.ReadFile(filepath.Join(root, "Makefile"))
	if err != nil {
		return false
	}
	for _, line := range strings.Split(string(data), "\n") {
		if strings.HasPrefix(line, target+":") {
			return true
		}
	}
	return false
}

// relatedTests maps changed files to the existing test files that cover them,
// by each ecosystem's naming convention. A changed test file maps to itself.
func relatedTests(root string, changed []string) []string {
	seen := map[string]bool{}
	var out []string
	add := func(p string) {
		if seen[p] {
			return
		}
		if fi, err := os.Stat(filepath.Join(root, p)); err == nil && !fi.IsDir() {
			seen[p] = true
			out = append(out, p)
		}
	}
	for _, f := range changed {
		f = filepath.ToSlash(f)
		dir, base := path.Dir(f), path.Base(f) // slash paths: path, not filepath
		ext := path.Ext(base)
		stem := strings.TrimSuffix(base, ext)
		if isTestFile(f) {
			add(f)
			continue
		}
		switch ext {
		case ".rb":
			for _, pre := range []string{"app/", "lib/"} {
				if rest, ok := strings.CutPrefix(f, pre); ok {
					rest = strings.TrimSuffix(rest, ".rb")
					if pre == "lib/" {
						add("test/lib/" + rest + "_test.rb")
						add("spec/lib/" + rest + "_spec.rb")
					}
					add("test/" + rest + "_test.rb")
					add("spec/" + rest + "_spec.rb")
				}
			}
		case ".erb", ".haml", ".slim":
			// app/views/errors/show.html.erb → the errors controller's tests.
			if rest, ok := strings.CutPrefix(dir, "app/views/"); ok {
				add("test/controllers/" + rest + "_controller_test.rb")
				add("spec/requests/" + rest + "_spec.rb")
				add("spec/controllers/" + rest + "_controller_spec.rb")
			}
		case ".py":
			add(dir + "/test_" + base)
			add(dir + "/" + stem + "_test.py")
			add("tests/test_" + base)
			add("tests/" + dir + "/test_" + base)
			add("test/test_" + base)
		case ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".vue", ".svelte":
			for _, e := range []string{".ts", ".tsx", ".js", ".jsx", ".mjs"} {
				for _, kind := range []string{".test", ".spec"} {
					add(dir + "/" + stem + kind + e)
					add(dir + "/__tests__/" + stem + kind + e)
					add(dir + "/__tests__/" + stem + e)
				}
			}
		}
	}
	sort.Strings(out)
	return out
}

func isTestFile(f string) bool {
	base := filepath.Base(f)
	for _, s := range []string{"_test.rb", "_spec.rb", "_test.go", "_test.py"} {
		if strings.HasSuffix(base, s) {
			return true
		}
	}
	if strings.HasPrefix(base, "test_") && strings.HasSuffix(base, ".py") {
		return true
	}
	return strings.Contains(base, ".test.") || strings.Contains(base, ".spec.")
}

// goPackages maps changed .go files to their package patterns (./dir).
func goPackages(changed []string) []string {
	seen := map[string]bool{}
	var out []string
	for _, f := range changed {
		if !strings.HasSuffix(f, ".go") {
			continue
		}
		p := "./" + path.Dir(filepath.ToSlash(f))
		if p == "./." {
			p = "."
		}
		if !seen[p] {
			seen[p] = true
			out = append(out, p)
		}
	}
	sort.Strings(out)
	return out
}

// runVerifyCmd is `rnav verify`: run the check on demand, show what would run
// (--detect), or confirm a check into .rnav/verify (--save [cmd]).
func runVerifyCmd(args []string) {
	root := mustWd("verify")
	args, detect := takeFlag(args, "--detect")
	args, save := takeFlag(args, "--save")
	if !save { // --save's command may carry its own flags (go test -run X)
		checkCmdFlags("verify", args)
	}
	args, related := takeFlag(args, "--related")
	var rest []string
	for _, a := range args {
		if a != "verify" {
			rest = append(rest, a)
		}
	}
	switch {
	case save:
		cmd := strings.Join(rest, " ")
		why := "given"
		if cmd == "" {
			d, ok := detectVerify(root)
			if !ok {
				fmt.Fprintln(os.Stderr, "rnav verify: nothing detected to save — pass the command: rnav verify --save '<cmd>'")
				os.Exit(2)
			}
			cmd, why = d.cmd, d.why
		}
		script := "#!/bin/sh\n" +
			"# Written by `rnav verify --save` (" + why + "). rnav runs this after an\n" +
			"# edit committed with --verify; edit it freely. It sees:\n" +
			"#   RNAV_CHANGED_FILES  files the edit touched (space-separated)\n" +
			"#   RNAV_RELATED_TESTS  with --verify=related: tests mapped from them\n" +
			"#                       (empty otherwise, so the full suite runs)\n" +
			"set -e\n" + cmd + "\n"
		hookPath := filepath.Join(root, ".rnav", "verify")
		if err := atomic.WriteFile(hookPath, []byte(script)); err != nil {
			fmt.Fprintln(os.Stderr, "rnav verify:", err)
			os.Exit(1)
		}
		if err := os.Chmod(hookPath, 0o755); err != nil {
			fmt.Fprintln(os.Stderr, "rnav verify:", err)
			os.Exit(1)
		}
		fmt.Fprintf(os.Stderr, "saved .rnav/verify: %s\n", cmd)
	case detect:
		if _, label, ok := verifyCommand(root, os.Getenv); ok {
			fmt.Fprintf(os.Stdout, "configured: %s\n", label)
		} else {
			fmt.Fprintln(os.Stdout, "configured: none (--verify exits 3, edit applied but unchecked)")
		}
		if d, ok := detectVerify(root); ok {
			fmt.Fprintf(os.Stdout, "detected:   %s   (%s)\n", d.cmd, d.why)
		}
	default:
		mode := verifyAll
		if related {
			mode = verifyRelated
		}
		runVerify(root, mode, rest)
	}
}
