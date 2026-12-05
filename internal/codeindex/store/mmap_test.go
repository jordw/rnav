package store

import (
	"os"
	"path/filepath"
	"testing"
)

func TestMapReadOnly(t *testing.T) {
	p := filepath.Join(t.TempDir(), "f")
	want := "hello, mapped world"
	if err := os.WriteFile(p, []byte(want), 0o600); err != nil {
		t.Fatal(err)
	}
	f, err := os.Open(p)
	if err != nil {
		t.Fatal(err)
	}
	defer f.Close()
	data, release, err := mapReadOnly(f, len(want))
	if err != nil {
		t.Fatal(err)
	}
	got := string(data)
	release()
	if got != want {
		t.Fatalf("got %q want %q", got, want)
	}
}
