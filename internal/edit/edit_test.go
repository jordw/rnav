package edit

import (
	"crypto/sha256"
	"encoding/hex"
	"os"
	"path/filepath"
	"testing"
)

func tmpFile(t *testing.T, content string) string {
	t.Helper()
	path := filepath.Join(t.TempDir(), "test.go")
	if err := os.WriteFile(path, []byte(content), 0644); err != nil {
		t.Fatal(err)
	}
	return path
}

func readFile(t *testing.T, path string) string {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	return string(data)
}

func hashOf(content string) string {
	sum := sha256.Sum256([]byte(content))
	return hex.EncodeToString(sum[:])[:16]
}

// --- FileHash ---

func TestFileHash(t *testing.T) {
	content := "hello world"
	path := tmpFile(t, content)

	got, err := FileHash(path)
	if err != nil {
		t.Fatal(err)
	}
	want := hashOf(content)
	if got != want {
		t.Errorf("FileHash = %q, want %q", got, want)
	}
}

func TestFileHash_NotFound(t *testing.T) {
	_, err := FileHash("/nonexistent/file.go")
	if err == nil {
		t.Error("expected error for missing file")
	}
}

// --- Issue 1: Hash length (16 hex chars / 64 bits) ---

func TestHashBytes_Length16(t *testing.T) {
	h := HashBytes([]byte("hello world"))
	if len(h) != 16 {
		t.Errorf("HashBytes length = %d, want 16", len(h))
	}
	// Verify it's valid hex
	for _, c := range h {
		if !((c >= '0' && c <= '9') || (c >= 'a' && c <= 'f')) {
			t.Errorf("HashBytes contains non-hex char: %c", c)
		}
	}
}

func TestFileHash_Length16(t *testing.T) {
	path := tmpFile(t, "test content for hash length")
	h, err := FileHash(path)
	if err != nil {
		t.Fatal(err)
	}
	if len(h) != 16 {
		t.Errorf("FileHash length = %d, want 16", len(h))
	}
}

func TestHashBytes_DifferentInputsDiffer(t *testing.T) {
	h1 := HashBytes([]byte("input one"))
	h2 := HashBytes([]byte("input two"))
	if h1 == h2 {
		t.Error("different inputs produced same hash")
	}
}
