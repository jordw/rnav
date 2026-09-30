package dispatch

// Two guards around --verify, from agent field feedback:
//
//   - side effects: a verify run is not read-only. A Rails test run re-dumps
//     db/structure.sql, a formatter rewrites files, a build regenerates code — and
//     the agent commits it without noticing. runVerify snapshots the git working
//     tree before and after the check and reports every path the CHECK changed
//     (distinct from what the edit changed).
//   - generated files: an edit to a lock file or a schema dump is almost always
//     a mistake (or should be done by the generator). plan and commit say so.

import (
	"bytes"
	"crypto/sha256"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"sort"
	"strings"

	"github.com/jordw/rnav/internal/plan"
)

// treeState maps a repo-relative path that git reports as not-clean to a hash
// of its content ("" when the path is gone), plus whether git tracks it.
type treeState struct {
	hash    map[string]string
	tracked map[string]bool
}

// gitTreeState snapshots the dirty/untracked paths of the working tree. ok is
// false outside a git repo (or when git is unavailable) — the check is skipped.
func gitTreeState(root string) (treeState, bool) {
	c := exec.Command("git", "status", "--porcelain=v1", "-z", "--untracked-files=all")
	c.Dir = root
	out, err := c.Output()
	if err != nil {
		return treeState{}, false
	}
	top := gitTopLevel(root)
	st := treeState{hash: map[string]string{}, tracked: map[string]bool{}}
	recs := strings.Split(string(out), "\x00")
	for i := 0; i < len(recs); i++ {
		r := recs[i]
		if len(r) < 4 {
			continue
		}
		code, p := r[:2], r[3:]
		if code[0] == 'R' || code[0] == 'C' {
			i++ // the rename source follows as its own record
		}
		abs := filepath.Join(top, p)
		rel := relPath(abs, root)
		st.hash[rel] = fileHash(abs)
		st.tracked[rel] = code != "??"
	}
	return st, true
}

func gitTopLevel(root string) string {
	c := exec.Command("git", "rev-parse", "--show-toplevel")
	c.Dir = root
	if out, err := c.Output(); err == nil {
		return strings.TrimSpace(string(out))
	}
	return root
}

func fileHash(path string) string {
	b, err := os.ReadFile(path)
	if err != nil {
		return ""
	}
	h := sha256.Sum256(b)
	return fmt.Sprintf("%x", h[:8])
}

// sideEffect is one path the verify command changed.
type sideEffect struct {
	path, what string // what: "modified" | "created" | "deleted" | "restored"
	tracked    bool
}

// diffTreeState lists the paths whose state differs between two snapshots
// taken around the verify command — i.e. the check's own writes.
func diffTreeState(before, after treeState) []sideEffect {
	var fx []sideEffect
	for p, h := range after.hash {
		old, was := before.hash[p]
		switch {
		case !was && !after.tracked[p]:
			fx = append(fx, sideEffect{p, "created", false})
		case !was:
			fx = append(fx, sideEffect{p, "modified", true})
		case old != h && h == "":
			fx = append(fx, sideEffect{p, "deleted", after.tracked[p]})
		case old != h:
			fx = append(fx, sideEffect{p, "modified", after.tracked[p]})
		}
	}
	for p := range before.hash {
		if _, still := after.hash[p]; !still {
			// Dirty before, clean now: the check put it back to HEAD (a
			// formatter or `git checkout` in the check) — or deleted an untracked file.
			what := "restored"
			if !before.tracked[p] {
				what = "deleted"
			}
			fx = append(fx, sideEffect{p, what, before.tracked[p]})
		}
	}
	sort.Slice(fx, func(i, j int) bool { return fx[i].path < fx[j].path })
	return fx
}

// reportSideEffects prints what the verify command wrote to the working tree.
// Tracked-file changes lead: they are the ones that end up in a commit.
func reportSideEffects(root string, fx []sideEffect) {
	if len(fx) == 0 {
		return
	}
	var tracked, other []sideEffect
	for _, f := range fx {
		if f.tracked {
			tracked = append(tracked, f)
		} else {
			other = append(other, f)
		}
	}
	if len(tracked) > 0 {
		fmt.Fprintf(os.Stderr, "verify: WARNING — the check itself changed %d tracked file(s) — these writes are the check's, not your edit's:\n", len(tracked))
		var paths []string
		for _, f := range tracked {
			fmt.Fprintf(os.Stderr, "  %-8s %s%s\n", f.what, f.path, generatedSuffix(root, f.path))
			paths = append(paths, shellQuote(f.path))
		}
		fmt.Fprintf(os.Stderr, "  review before committing; to discard: git checkout -- %s\n", strings.Join(paths, " "))
	}
	if len(other) > 0 {
		const max = 8
		fmt.Fprintf(os.Stderr, "verify: note — the check created/removed %d untracked file(s):", len(other))
		for i, f := range other {
			if i == max {
				fmt.Fprintf(os.Stderr, " … (+%d)", len(other)-max)
				break
			}
			fmt.Fprintf(os.Stderr, " %s", f.path)
		}
		fmt.Fprintln(os.Stderr)
	}
}

// generatedNames are files that tools write and humans (and agents) should not:
// lock files and schema dumps. Matched on the base name.
var generatedNames = map[string]string{
	"structure.sql":       "schema dump — rewritten by db:migrate / test runs",
	"schema.rb":           "schema dump — rewritten by db:migrate / test runs",
	"Gemfile.lock":        "lock file — change via bundle",
	"package-lock.json":   "lock file — change via npm",
	"npm-shrinkwrap.json": "lock file — change via npm",
	"yarn.lock":           "lock file — change via yarn",
	"pnpm-lock.yaml":      "lock file — change via pnpm",
	"bun.lockb":           "lock file — change via bun",
	"go.sum":              "checksum file — change via go mod",
	"Cargo.lock":          "lock file — change via cargo",
	"poetry.lock":         "lock file — change via poetry",
	"Pipfile.lock":        "lock file — change via pipenv",
	"uv.lock":             "lock file — change via uv",
	"composer.lock":       "lock file — change via composer",
	"Podfile.lock":        "lock file — change via pod",
	"Package.resolved":    "lock file — change via swift package",
	"flake.lock":          "lock file — change via nix flake",
}

// generatedWhy says why a file looks generated, or "" if it doesn't: a known
// lock/dump name, a generated-code suffix, or the conventional "Code generated
// … DO NOT EDIT." header in its first lines.
func generatedWhy(path string) string {
	base := filepath.Base(path)
	if why, ok := generatedNames[base]; ok {
		return why
	}
	for _, suf := range []string{".pb.go", "_pb2.py", ".min.js", ".min.css", ".g.dart", ".generated.ts"} {
		if strings.HasSuffix(base, suf) {
			return "generated code (" + suf + ")"
		}
	}
	f, err := os.Open(path)
	if err != nil {
		return ""
	}
	defer f.Close()
	head := make([]byte, 1024)
	n, _ := f.Read(head)
	head = head[:n]
	if bytes.Contains(head, []byte("DO NOT EDIT")) || bytes.Contains(head, []byte("@generated")) {
		return "marked generated in its header"
	}
	return ""
}

func generatedSuffix(root, rel string) string {
	if why := generatedWhy(filepath.Join(root, rel)); why != "" {
		return "   (" + why + ")"
	}
	return ""
}

// warnGenerated prints one line per generated file in files (absolute or
// root-relative). verb says where we are: "plan touches" / "edited".
func warnGenerated(root, verb string, files []string) {
	seen := map[string]bool{}
	for _, f := range files {
		abs := f
		if !filepath.IsAbs(abs) {
			abs = filepath.Join(root, f)
		}
		if seen[abs] {
			continue
		}
		seen[abs] = true
		if why := generatedWhy(abs); why != "" {
			fmt.Fprintf(os.Stderr, "warning: %s %s — a generated file (%s); regenerate it with its tool rather than editing by hand\n",
				verb, relPath(abs, root), why)
		}
	}
}

// planFiles lists the distinct files a plan's hunks touch.
func planFiles(pl *plan.Plan) []string {
	var files []string
	for _, h := range pl.Hunks {
		files = append(files, h.File)
	}
	return files
}
