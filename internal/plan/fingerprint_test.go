package plan

import (
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"math/rand"
	"testing"
)

// legacyFingerprint is Fingerprint as it was before the generated preimage,
// kept to check the two agree: plan caches written by older builds must
// still match.
func legacyFingerprint(p *Plan) string {
	if len(p.Hunks) == 0 {
		return ""
	}
	h := sha256.New()
	for _, hunk := range p.Hunks {
		fmt.Fprintf(h, "%s\x00%d\x00%d\x00%s\x00", hunk.File, hunk.Offset, hunk.Len, hunk.Repl)
	}
	return hex.EncodeToString(h.Sum(nil))[:12]
}

func TestFingerprint_MatchesLegacy(t *testing.T) {
	r := rand.New(rand.NewSource(1))
	pick := func(alpha string, n int) string {
		b := make([]byte, r.Intn(n))
		for i := range b {
			b[i] = alpha[r.Intn(len(alpha))]
		}
		return string(b)
	}
	for i := 0; i < 20000; i++ {
		p := &Plan{}
		for j := r.Intn(5); j > 0; j-- {
			p.Hunks = append(p.Hunks, Hunk{
				File:   pick("ab/.\xff\x00é", 8),
				Offset: []int{0, 9, 10, 99, 1234567, r.Int()}[r.Intn(6)],
				Len:    r.Intn(1000),
				Repl:   pick("x\n\x00\xe2\x82", 6),
			})
		}
		if got, want := p.Fingerprint(), legacyFingerprint(p); got != want {
			t.Fatalf("%+v: fingerprint %s, legacy %s", p.Hunks, got, want)
		}
	}
}
