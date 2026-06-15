package langspec

import (
	"strings"
	"testing"
)

func TestReport_OneRowPerRegistryEntry(t *testing.T) {
	rows := Report()
	if len(rows) != len(Registry) {
		t.Fatalf("Report() returned %d rows, want %d", len(rows), len(Registry))
	}
	for i, row := range rows {
		c := &Registry[i]
		if row.ID != c.ID {
			t.Errorf("row[%d].ID = %q, want %q (order should match Registry)", i, row.ID, c.ID)
		}
	}
}

func TestReport_ScalaShowsParserButNotScope(t *testing.T) {
	for _, row := range Report() {
		if row.ID != "scala" {
			continue
		}
		caps := strings.Join(row.Capabilities, ",")
		if !strings.Contains(caps, "symbols") || !strings.Contains(caps, "imports") {
			t.Errorf("scala caps = %v, want symbols+imports", row.Capabilities)
		}
		if strings.Contains(caps, "scope") || strings.Contains(caps, "rename") {
			t.Errorf("scala caps = %v, should not contain scope/rename", row.Capabilities)
		}
		if len(row.Limitations) == 0 {
			t.Errorf("scala should have limitations listed")
		}
		return
	}
	t.Fatal("scala not in report")
}

func TestUnsupportedReason_ScalaScopeRename(t *testing.T) {
	got := UnsupportedReason("foo.scala", "rename")
	if !strings.Contains(got, "Scala") {
		t.Errorf("reason = %q, want it to mention Scala", got)
	}
	if !strings.Contains(got, "symbols") || !strings.Contains(got, "imports") {
		t.Errorf("reason = %q, should list capabilities Scala does have", got)
	}
	if !strings.Contains(got, "rename") {
		t.Errorf("reason = %q, should name the missing capability", got)
	}
}

func TestUnsupportedReason_SupportedReturnsEmpty(t *testing.T) {
	if got := UnsupportedReason("foo.go", "rename"); got != "" {
		t.Errorf("UnsupportedReason(foo.go, rename) = %q, want empty (Go supports rename)", got)
	}
	if got := UnsupportedReason("foo.scala", "imports"); got != "" {
		t.Errorf("UnsupportedReason(foo.scala, imports) = %q, want empty (Scala supports imports)", got)
	}
}

func TestUnsupportedReason_UnknownExt(t *testing.T) {
	// Unknown extension: return empty so the caller's existing
	// "unsupported language" wording wins. The registry only enriches
	// the registered-but-incapable case.
	if got := UnsupportedReason("foo.unk", "rename"); got != "" {
		t.Errorf("UnsupportedReason(foo.unk) = %q, want empty", got)
	}
}

func TestJoinHuman(t *testing.T) {
	cases := map[string]string{
		"":     "",
		"a":    "a",
		"a,b":  "a and b",
		"a,b,c": "a, b, and c",
	}
	for input, want := range cases {
		var items []string
		if input != "" {
			items = strings.Split(input, ",")
		}
		if got := joinHuman(items); got != want {
			t.Errorf("joinHuman(%v) = %q, want %q", items, got, want)
		}
	}
}
