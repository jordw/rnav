// Command handofflog stands in for rnav-go in the Go-vs-Rust harnesses
// (scripts/rsdiff, scripts/rsdiff-edit): the Rust rnav finds it through
// RNAV_GO, so every hand-off to Go (a whole command, or an index write via
// `__ensure-index`) is appended to $RNAV_HANDOFF_LOG, one line of
// arguments, and then run by the real Go binary, $RNAV_HANDOFF_REAL, with
// the same stdin, stdout, stderr and exit code. A command that must run
// natively fails its check when the log is not empty. It changes no rnav
// behaviour.
package main

import (
	"errors"
	"os"
	"os/exec"
	"strings"
)

func main() {
	if f, err := os.OpenFile(os.Getenv("RNAV_HANDOFF_LOG"), os.O_APPEND|os.O_CREATE|os.O_WRONLY, 0o644); err == nil {
		f.WriteString(strings.Join(os.Args[1:], " ") + "\n")
		f.Close()
	}
	real := os.Getenv("RNAV_HANDOFF_REAL")
	if self, err := os.Executable(); err != nil || real == "" || sameFile(self, real) {
		os.Stderr.WriteString("handofflog: RNAV_HANDOFF_REAL must name the Go rnav, not this wrapper\n")
		os.Exit(2)
	}
	c := exec.Command(real, os.Args[1:]...)
	c.Stdin, c.Stdout, c.Stderr = os.Stdin, os.Stdout, os.Stderr
	if err := c.Run(); err != nil {
		var e *exec.ExitError
		if errors.As(err, &e) {
			os.Exit(e.ExitCode())
		}
		os.Stderr.WriteString("handofflog: " + err.Error() + "\n")
		os.Exit(2)
	}
}

func sameFile(a, b string) bool {
	x, err1 := os.Stat(a)
	y, err2 := os.Stat(b)
	return err1 == nil && err2 == nil && os.SameFile(x, y)
}
