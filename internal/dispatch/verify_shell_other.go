//go:build !windows

package dispatch

import "os/exec"

// cmdExeCommand only exists for Windows; platformArgv never yields a cmd
// argv elsewhere, so this runs the line through sh if it is ever reached.
func cmdExeCommand(line string) *exec.Cmd {
	return exec.Command("sh", "-c", line)
}
