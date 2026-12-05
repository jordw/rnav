package dispatch

import (
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
)

// The build check is described portably by verifyCommand — a hook script
// ([".rnav/verify" path]), a shell line (["sh", "-c", line]) or a plain argv
// — and made runnable for this OS here. On unix that is the identity. On
// Windows there is no sh on a stock system: rnav looks for one (PATH, then
// Git for Windows' own), runs a shell line through cmd.exe when there is
// none, and refuses a hook script with an error naming Git Bash.

// shellProbe is what findShell asks of the system, injected for tests.
type shellProbe struct {
	goos        string
	lookPath    func(string) (string, error)
	gitExecPath func() string // `git --exec-path`, "" when git is absent
	exists      func(string) bool
}

func systemShellProbe() shellProbe {
	return shellProbe{
		goos:     runtime.GOOS,
		lookPath: exec.LookPath,
		gitExecPath: func() string {
			out, err := exec.Command("git", "--exec-path").Output()
			if err != nil {
				return ""
			}
			return strings.TrimSpace(string(out))
		},
		exists: func(p string) bool {
			fi, err := os.Stat(p)
			return err == nil && !fi.IsDir()
		},
	}
}

// findShell returns a POSIX sh to run checks with, or "" when there is none.
// On Windows, Git for Windows ships one that is usually not on PATH: its
// `git --exec-path` is <git>/mingw64/libexec/git-core (clangarm64/... on
// arm64) and git.exe on PATH is usually <git>/cmd/git.exe; the shell is
// <git>/bin/sh.exe (which sets up PATH for the MSYS tools), else
// <git>/usr/bin/sh.exe.
func findShell(p shellProbe) string {
	if sh, err := p.lookPath("sh"); err == nil {
		return sh
	}
	if p.goos != "windows" {
		return ""
	}
	var roots []string
	if ep := p.gitExecPath(); ep != "" {
		roots = append(roots, filepath.Join(filepath.FromSlash(ep), "..", "..", ".."))
	}
	if git, err := p.lookPath("git"); err == nil {
		roots = append(roots, filepath.Join(filepath.Dir(git), ".."))
	}
	for _, r := range roots {
		for _, rel := range []string{"bin/sh.exe", "usr/bin/sh.exe"} {
			if c := filepath.Join(r, filepath.FromSlash(rel)); p.exists(c) {
				return c
			}
		}
	}
	return ""
}

// platformArgv turns verifyCommand's portable argv into one this OS can
// exec. hook reports whether argv is the .rnav/verify script.
func platformArgv(argv []string, hook bool, p shellProbe) ([]string, error) {
	if p.goos != "windows" {
		return argv, nil
	}
	isShellLine := len(argv) == 3 && argv[0] == "sh" && argv[1] == "-c"
	if !hook && !isShellLine {
		return argv, nil
	}
	sh := findShell(p)
	switch {
	case sh != "" && hook:
		// Run relative to the repo root (the check's working directory):
		// MSYS sh takes a slash path without any drive-letter translation.
		return []string{sh, ".rnav/verify"}, nil
	case sh != "":
		return []string{sh, "-c", argv[2]}, nil
	case hook:
		return nil, fmt.Errorf(".rnav/verify is a shell script and no sh was found: " +
			"install Git for Windows (it ships Git Bash's sh.exe), or remove .rnav/verify " +
			"and set RNAV_VERIFY_CMD to a cmd.exe command line")
	default:
		return []string{"cmd", "/c", argv[2]}, nil
	}
}

// checkCmd builds the exec.Cmd for one runnable argv. A ["cmd", "/c", line]
// argv passes line to cmd.exe verbatim (see rawCmdLine).
func checkCmd(argv []string) *exec.Cmd {
	if len(argv) == 3 && argv[0] == "cmd" && argv[1] == "/c" {
		return cmdExeCommand(argv[2])
	}
	return exec.Command(argv[0], argv[1:]...)
}

// cmdExeLine is the raw Windows command line for running line under cmd.exe:
// /s makes cmd strip exactly the outer quotes and keep the rest as typed, so
// quotes and && inside line reach cmd untouched (Go's per-argument escaping
// would mangle them).
func cmdExeLine(line string) string {
	return `cmd.exe /d /s /c "` + line + `"`
}
