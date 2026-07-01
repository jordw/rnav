package plancache

import (
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestKey_StableAndDiscriminating(t *testing.T) {
	base := Key("Old", "New", "", "", false, false)
	if base == "" {
		t.Fatal("empty key")
	}
	// Same inputs → same key (plan and commit must agree).
	if again := Key("Old", "New", "", "", false, false); again != base {
		t.Errorf("key not stable: %s vs %s", base, again)
	}
	// Any intent field that changes the plan must change the key.
	for _, k := range []string{
		Key("Old2", "New", "", "", false, false),
		Key("Old", "New2", "", "", false, false),
		Key("Old", "New", "internal/x", "", false, false),
		Key("Old", "New", "", "tight", false, false),
		Key("Old", "New", "", "", true, false),
		Key("Old", "New", "", "", false, true),
	} {
		if k == base {
			t.Errorf("key collided with base for a distinct intent: %s", k)
		}
	}
	// The NUL separator must prevent field-split collisions.
	if Key("a", "bc", "", "", false, false) == Key("ab", "c", "", "", false, false) {
		t.Error("field-split collision: (a,bc) keyed same as (ab,c)")
	}
}

func TestWriteLookupConsume(t *testing.T) {
	dir := t.TempDir()
	key := Key("Old", "New", "", "", false, false)

	if _, ok := Lookup(dir, key); ok {
		t.Fatal("lookup hit before any write")
	}

	Write(dir, key, "abc123")
	got, ok := Lookup(dir, key)
	if !ok || got != "abc123" {
		t.Fatalf("lookup after write = %q,%v, want abc123,true", got, ok)
	}

	Consume(dir, key)
	if _, ok := Lookup(dir, key); ok {
		t.Error("lookup hit after consume")
	}
}

func TestLookup_ExpiredEntryIsMiss(t *testing.T) {
	dir := t.TempDir()
	key := Key("Old", "New", "", "", false, false)
	Write(dir, key, "deadbeef")

	// Backdate the entry past the TTL; it must read as a miss (and be swept).
	p := entryPath(dir, key)
	old := time.Now().Add(-TTL - time.Minute)
	if err := os.Chtimes(p, old, old); err != nil {
		t.Fatal(err)
	}
	if _, ok := Lookup(dir, key); ok {
		t.Error("expired entry read as a hit")
	}
	if _, err := os.Stat(p); !os.IsNotExist(err) {
		t.Error("expired entry not removed on lookup")
	}
}

func TestWrite_SweepsExpiredSiblings(t *testing.T) {
	dir := t.TempDir()
	stale := Key("Stale", "X", "", "", false, false)
	Write(dir, stale, "old")
	p := entryPath(dir, stale)
	old := time.Now().Add(-TTL - time.Minute)
	if err := os.Chtimes(p, old, old); err != nil {
		t.Fatal(err)
	}

	// A fresh write for a different key sweeps the expired sibling.
	Write(dir, Key("Fresh", "Y", "", "", false, false), "new")
	if _, err := os.Stat(p); !os.IsNotExist(err) {
		t.Error("stale sibling survived a sweep")
	}
	if entries, _ := os.ReadDir(filepath.Join(dir, "plans")); len(entries) != 1 {
		t.Errorf("plans dir has %d entries, want 1 (only the fresh one)", len(entries))
	}
}
