package plancache

import (
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestKey_StableAndDiscriminating(t *testing.T) {
	base := Key("rename", "Old", "New", "", "", false)
	if base == "" {
		t.Fatal("empty key")
	}
	// Same inputs → same key (plan and commit must agree).
	if again := Key("rename", "Old", "New", "", "", false); again != base {
		t.Errorf("key not stable: %s vs %s", base, again)
	}
	// Any intent field that changes the plan must change the key.
	for _, k := range []string{
		Key("rename", "Old2", "New", "", "", false),
		Key("rename", "Old", "New2", "", "", false),
		Key("rename", "Old", "New", "internal/x", "", false),
		Key("rename", "Old", "New", "", "tight", false),
		Key("rename", "Old", "New", "", "", true), // substring
	} {
		if k == base {
			t.Errorf("key collided with base for a distinct intent: %s", k)
		}
	}
	// The NUL separator must prevent field-split collisions.
	if Key("rename", "a", "bc", "", "", false) == Key("rename", "ab", "c", "", "", false) {
		t.Error("field-split collision: (a,bc) keyed same as (ab,c)")
	}
}

func TestWriteLookupConsume(t *testing.T) {
	dir := t.TempDir()
	key := Key("rename", "Old", "New", "", "", false)

	if _, ok := Lookup(dir, key); ok {
		t.Fatal("lookup hit before any write")
	}

	if err := Write(dir, key, "abc123"); err != nil {
		t.Fatal(err)
	}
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
	key := Key("rename", "Old", "New", "", "", false)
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
	stale := Key("rename", "Stale", "X", "", "", false)
	Write(dir, stale, "old")
	p := entryPath(dir, stale)
	old := time.Now().Add(-TTL - time.Minute)
	if err := os.Chtimes(p, old, old); err != nil {
		t.Fatal(err)
	}

	// A fresh write for a different key sweeps the expired sibling.
	Write(dir, Key("rename", "Fresh", "Y", "", "", false), "new")
	if _, err := os.Stat(p); !os.IsNotExist(err) {
		t.Error("stale sibling survived a sweep")
	}
	if entries, _ := os.ReadDir(filepath.Join(dir, "plans")); len(entries) != 1 {
		t.Errorf("plans dir has %d entries, want 1 (only the fresh one)", len(entries))
	}
}

func TestWrite_ReportsFailure(t *testing.T) {
	dir := t.TempDir()
	// A regular file where the plans directory belongs: the write can't land.
	if err := os.WriteFile(filepath.Join(dir, "plans"), nil, 0o644); err != nil {
		t.Fatal(err)
	}
	if err := Write(dir, Key("rename", "a", "b", "", "", false), "fp"); err == nil {
		t.Error("Write into an unwritable cache returned no error")
	}
}
