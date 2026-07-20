package dispatch

import (
	"errors"
	"strings"
	"testing"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
)

func TestAmbiguityBallot(t *testing.T) {
	amb := &ondemand.AmbiguousSymbolError{
		Name: "Balancer",
		Root: "/repo",
		Candidates: []ondemand.SymbolInfo{
			{Name: "Balancer", Type: "struct", File: "/repo/balancer.c", StartLine: 3},
			{Name: "Balancer", Type: "type", File: "/repo/balancer.h", StartLine: 4},
		},
	}
	got := ambiguityBallot(amb, "/repo")
	for _, want := range []string{
		`"Balancer" has 2 definitions`,
		"rnav focus balancer.c:Balancer",
		"# struct, line 3",
		"rnav focus balancer.h:Balancer",
		"# type, line 4",
	} {
		if !strings.Contains(got, want) {
			t.Errorf("ballot missing %q:\n%s", want, got)
		}
	}
	// Non-ambiguity errors fall through to the caller's own message.
	if got := ambiguityBallot(errors.New("plain miss"), "/repo"); got != "" {
		t.Errorf("plain error produced a ballot: %q", got)
	}
	if got := ambiguityBallot(nil, "/repo"); got != "" {
		t.Errorf("nil error produced a ballot: %q", got)
	}
}
