package dispatch

import (
	"context"
	"os"
	"path/filepath"
	"testing"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
)

func TestMemberSymbol(t *testing.T) {
	dir := t.TempDir()
	// A Ruby class whose members nest lexically, and a Go type whose method
	// lives OUTSIDE the type's span — the two shapes Container:member must
	// resolve (span-nesting and receiver matching respectively).
	ruby := "class TemperatureDecisionService\n" +
		"  def decision\n" +
		"    :idle\n" +
		"  end\n" +
		"end\n"
	goSrc := "package p\n" +
		"type Plan struct {\n" +
		"\tHunks []int\n" +
		"}\n" +
		"func (p *Plan) Fingerprint() string { return \"\" }\n" +
		"func Fingerprint() string { return \"free function\" }\n"
	if err := os.WriteFile(filepath.Join(dir, "svc.rb"), []byte(ruby), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(dir, "plan.go"), []byte(goSrc), 0o644); err != nil {
		t.Fatal(err)
	}
	od := ondemand.NewOnDemand(dir)
	ctx := context.Background()

	resolve := func(container string) *ondemand.SymbolInfo {
		t.Helper()
		sym, err := od.ResolveSymbol(ctx, container)
		if err != nil || sym == nil {
			t.Fatalf("container %q did not resolve: %v", container, err)
		}
		return sym
	}

	// Lexically nested member (Ruby).
	if got := memberSymbol(ctx, od, resolve("TemperatureDecisionService"), "decision"); got == nil || got.Type != "method" {
		t.Errorf("Class:method (nested) = %+v, want the decision method", got)
	}
	// Receiver-declared member outside the container's span (Go) — and the
	// same-named free function must NOT win.
	got := memberSymbol(ctx, od, resolve("Plan"), "Fingerprint")
	if got == nil || got.Receiver != "Plan" {
		t.Errorf("Type:Method (receiver) = %+v, want Plan's method, not the free function", got)
	}
	// A name that isn't a member resolves to nothing.
	if got := memberSymbol(ctx, od, resolve("Plan"), "decision"); got != nil {
		t.Errorf("Plan:decision = %+v, want nil", got)
	}
}
