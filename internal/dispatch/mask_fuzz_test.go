package dispatch

import (
	"testing"

	"github.com/jordw/rnav/internal/plan"
)

// FuzzMaskProblem: any mask against any code-first ballot (the order every
// voted plan has). A mask passes exactly when it is empty, or only 0/1/?,
// no longer than the ballot and covering every code candidate; and then
// every code candidate has an explicit vote, so none is skipped by a
// miscount. maskProblem's verdict is the generated votemask.CheckMask
// (spec/RnavCore/Mask.lean), so this fuzzes the code checkMask runs.
//
//	go test ./internal/dispatch -run=x -fuzz=FuzzMaskProblem
func FuzzMaskProblem(f *testing.F) {
	f.Add("", uint8(2), uint8(1), uint8(1))
	f.Add("10", uint8(2), uint8(1), uint8(0))
	f.Add("1", uint8(2), uint8(0), uint8(0))
	f.Add("1?0", uint8(1), uint8(1), uint8(1))
	f.Add("1110", uint8(1), uint8(1), uint8(1))
	f.Add("1x", uint8(2), uint8(0), uint8(0))
	f.Add("1é", uint8(1), uint8(1), uint8(0))
	f.Add("0", uint8(0), uint8(0), uint8(0))
	f.Fuzz(func(t *testing.T, mask string, nCode, nComment, nString uint8) {
		var pl plan.Plan
		for _, g := range []struct {
			class string
			n     uint8
		}{{"code", nCode % 40}, {"comment", nComment % 40}, {"string", nString % 40}} {
			for i := 0; i < int(g.n); i++ {
				pl.Hunks = append(pl.Hunks, plan.Hunk{ID: len(pl.Hunks), Class: g.class})
			}
		}
		chars := true
		for _, c := range mask {
			chars = chars && (c == '0' || c == '1' || c == '?')
		}
		want := mask == "" || chars && len(mask) <= len(pl.Hunks) && len(mask) >= int(nCode%40)
		msg := maskProblem(mask, &pl)
		if (msg == "") != want {
			t.Fatalf("mask %q on %d code/%d comment/%d string: problem %q, want ok=%v",
				mask, nCode%40, nComment%40, nString%40, msg, want)
		}
		if msg != "" || mask == "" {
			return
		}
		for _, h := range pl.Hunks {
			if h.Class == "code" && h.ID >= len(mask) {
				t.Fatalf("mask %q passed but code candidate %d has no vote", mask, h.ID)
			}
		}
	})
}
