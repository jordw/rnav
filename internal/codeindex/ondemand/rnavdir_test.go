package ondemand

import (
	"os"
	"path/filepath"
	"runtime"
	"testing"
)

func TestHomeRnavDir_UsesRnavHome(t *testing.T) {
	home := t.TempDir()
	t.Setenv("RNAV_HOME", home)
	root := t.TempDir()
	dir := HomeRnavDir(root)
	if filepath.Dir(filepath.Dir(dir)) != home {
		t.Errorf("dir %s not under RNAV_HOME %s", dir, home)
	}
	if _, err := os.Stat(filepath.Join(dir, "root.txt")); err != nil {
		t.Errorf("breadcrumb missing: %v", err)
	}
}

// An RNAV_HOME (or $HOME) that can't hold the data dir must not silently drop
// the plan cache and index: fall back to the in-repo .rnav/.
func TestHomeRnavDir_FallsBackWhenUnwritable(t *testing.T) {
	notADir := filepath.Join(t.TempDir(), "file")
	if err := os.WriteFile(notADir, nil, 0o644); err != nil {
		t.Fatal(err)
	}
	t.Setenv("RNAV_HOME", notADir) // MkdirAll under a regular file fails, even as root
	root := t.TempDir()
	want := filepath.Join(root, ".rnav")
	if resolved, err := filepath.EvalSymlinks(root); err == nil {
		want = filepath.Join(resolved, ".rnav")
	}
	if got := HomeRnavDir(root); got != want {
		t.Errorf("HomeRnavDir = %s, want fallback %s", got, want)
	}
	if fi, err := os.Stat(want); err != nil || !fi.IsDir() {
		t.Errorf("fallback dir not created: %v", err)
	}
}

func TestHomeRnavDir_FallsBackWhenReadOnly(t *testing.T) {
	if os.Geteuid() == 0 {
		t.Skip("root ignores directory permissions")
	}
	if runtime.GOOS == "windows" {
		t.Skip("directory permission bits do not restrict writes on Windows (and UserHomeDir reads USERPROFILE); TestHomeRnavDir_FallsBackWhenUnwritable covers the fallback there")
	}
	home := t.TempDir()
	if err := os.Chmod(home, 0o500); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { os.Chmod(home, 0o700) })
	t.Setenv("RNAV_HOME", "")
	t.Setenv("HOME", home)
	root := t.TempDir()
	if got := HomeRnavDir(root); filepath.Base(got) != ".rnav" {
		t.Errorf("HomeRnavDir = %s, want the in-repo .rnav fallback", got)
	}
}
