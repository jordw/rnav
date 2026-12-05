package refs

import (
	"bufio"
	"encoding/json"
	"os"
	"strings"
	"testing"
)

// TestClassifyDump is the Go side of the opt-in differential scripts
// (scripts/classify-diff-*.sh): with RNAV_CLASSIFY_DUMP naming a file of paths
// (one per line) it writes, to RNAV_CLASSIFY_OUT, one JSON object per path:
//
//	{"path": "...", "lang": "python", "ranges": [[start, end, class, open], ...]}
//
// with byte offsets and class 1 = comment, 2 = string. Skipped otherwise.
func TestClassifyDump(t *testing.T) {
	list, out := os.Getenv("RNAV_CLASSIFY_DUMP"), os.Getenv("RNAV_CLASSIFY_OUT")
	if list == "" || out == "" {
		t.Skip("set RNAV_CLASSIFY_DUMP and RNAV_CLASSIFY_OUT (see scripts/classify-diff-python.sh)")
	}
	paths, err := os.ReadFile(list)
	if err != nil {
		t.Fatal(err)
	}
	f, err := os.Create(out)
	if err != nil {
		t.Fatal(err)
	}
	defer f.Close()
	w := bufio.NewWriter(f)
	enc := json.NewEncoder(w)
	for _, p := range strings.Split(string(paths), "\n") {
		p = strings.TrimSpace(p)
		if p == "" {
			continue
		}
		src, err := os.ReadFile(p)
		if err != nil {
			t.Errorf("%s: %v", p, err)
			continue
		}
		lg := langFor(p)
		rs := classifiedRanges(src, lg)
		if err := checkRanges(len(src), rs); err != nil {
			t.Errorf("%s: %v", p, err)
		}
		row := struct {
			Path   string  `json:"path"`
			Lang   string  `json:"lang"`
			Ranges [][]int `json:"ranges"`
		}{Path: p, Lang: lg.name, Ranges: make([][]int, 0, len(rs))}
		for _, r := range rs {
			open := 0
			if r.open {
				open = 1
			}
			row.Ranges = append(row.Ranges, []int{r.start, r.end, int(r.class), open})
		}
		if err := enc.Encode(row); err != nil {
			t.Fatal(err)
		}
	}
	if err := w.Flush(); err != nil {
		t.Fatal(err)
	}
}
