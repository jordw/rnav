//go:build windows

package dispatch

import (
	"os/exec"
	"syscall"
)

func cmdExeCommand(line string) *exec.Cmd {
	c := exec.Command("cmd.exe")
	c.SysProcAttr = &syscall.SysProcAttr{CmdLine: cmdExeLine(line)}
	return c
}
