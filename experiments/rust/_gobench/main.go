// Command gobench is the Go side of the Rust spike (see ../MEMO.md). It
// times rnav's own code on the same inputs as the Rust `spike` binary.
//
// The leading underscore keeps this directory out of `./...`, so it never
// affects `go build ./...`, `go vet ./...` or `go test ./...`. Run it as
//
//	go run ./experiments/rust/_gobench walk     <root> [-n N]
//	go run ./experiments/rust/_gobench walkfast <root> [-n N] [--list]
//	go run ./experiments/rust/_gobench index    <root> [-n N] [--counting]
//	go run ./experiments/rust/_gobench fulltext <root> <pattern> [-n N]
//
// walk      rnav's walk.RepoFiles, unchanged.
// walkfast  Go-side tuning of the same walk (fastwalk.go): pre-classified
//
//	gitignore patterns, repo-relative paths carried down instead of
//	filepath.Rel, per-worker slices instead of a channel. Same file set.
//
// index     rnav's store.ExtractTrigrams + map inversion + store.BuildPostings
//
//	(or --counting: the counting-sort inversion also ported to Rust;
//	--fixed: extract without the duplicate-emission bug, see extract.go).
//
// fulltext  rnav's search.Fulltext vs an index-driven variant that reads only
//
//	the trigram candidates (no repo walk, no per-file stat).
package main

import (
	"bytes"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"runtime/pprof"
	"sort"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/jordw/rnav/internal/codeindex/ondemand"
	"github.com/jordw/rnav/internal/codeindex/staleness"
	"github.com/jordw/rnav/internal/codeindex/store"
	"github.com/jordw/rnav/internal/codeindex/walk"
	"github.com/jordw/rnav/internal/search"
)

func median(v []float64) float64 {
	s := append([]float64(nil), v...)
	sort.Float64s(s)
	return s[len(s)/2]
}

func minf(v []float64) float64 {
	m := v[0]
	for _, x := range v {
		if x < m {
			m = x
		}
	}
	return m
}

func since(t time.Time) float64 { return float64(time.Since(t).Microseconds()) / 1e3 }

func main() {
	args := os.Args[1:]
	if len(args) < 2 {
		fmt.Fprintln(os.Stderr, "usage: gobench walk|walkfast|index|fulltext <root> ...")
		os.Exit(2)
	}
	if p := os.Getenv("GOBENCH_CPUPROFILE"); p != "" {
		if f, err := os.Create(p); err == nil && pprof.StartCPUProfile(f) == nil {
			defer pprof.StopCPUProfile()
		}
	}
	cmd, root := args[0], args[1]
	root, _ = filepath.Abs(root)
	flag := func(f string) bool {
		for _, a := range args {
			if a == f {
				return true
			}
		}
		return false
	}
	n := 5
	for i, a := range args {
		if a == "-n" {
			n, _ = strconv.Atoi(args[i+1])
		}
	}

	switch cmd {
	case "walk", "walkfast":
		var times []float64
		var count int
		for i := 0; i < n; i++ {
			t := time.Now()
			var files []string
			if cmd == "walk" {
				_ = walk.RepoFiles(root, func(p string) error {
					files = append(files, p)
					return nil
				})
			} else {
				files = fastRepoFiles(root)
			}
			times = append(times, since(t))
			count = len(files)
			if flag("--list") {
				for j, f := range files {
					if cmd == "walk" {
						files[j], _ = filepath.Rel(root, f)
					}
				}
				sort.Strings(files)
				fmt.Println(strings.Join(files, "\n"))
				return
			}
		}
		fmt.Printf("go %s files=%d med=%.1fms min=%.1fms\n", cmd, count, median(times), minf(times))

	case "index":
		counting, fixed := flag("--counting"), flag("--fixed")
		var paths []string
		_ = walk.RepoFiles(root, func(p string) error {
			rel, _ := filepath.Rel(root, p)
			paths = append(paths, rel)
			return nil
		})
		sort.Strings(paths)
		workers := runtime.NumCPU()
		if workers < 8 {
			workers = 8
		}
		var te, ti []float64
		var summary string
		for it := 0; it < n; it++ {
			runtime.GC()
			t := time.Now()
			perFile := make([][]store.Trigram, len(paths))
			var next atomic.Int64
			var wg sync.WaitGroup
			for w := 0; w < workers; w++ {
				wg.Add(1)
				go func() {
					defer wg.Done()
					for {
						i := int(next.Add(1) - 1)
						if i >= len(paths) {
							return
						}
						data, err := os.ReadFile(filepath.Join(root, paths[i]))
						if err != nil || walk.IsBinary(data) {
							continue
						}
						if fixed {
							perFile[i] = extractFixed(data)
						} else {
							perFile[i] = store.ExtractTrigrams(data)
						}
					}
				}()
			}
			wg.Wait()
			te = append(te, since(t))

			t = time.Now()
			var post []byte
			var entries []store.TrigramEntry
			if counting {
				post, entries = invertCounting(perFile)
			} else {
				// Exactly buildFullFromWalk's inversion.
				triMap := make(map[store.Trigram][]uint32)
				for i, tris := range perFile {
					for _, tr := range tris {
						triMap[tr] = append(triMap[tr], uint32(i))
					}
				}
				post, entries = store.BuildPostings(triMap)
			}
			ti = append(ti, since(t))
			occ := 0
			for _, v := range perFile {
				occ += len(v)
			}
			summary = fmt.Sprintf("files=%d occurrences=%d trigrams=%d postings=%dB digest=%016x",
				len(paths), occ, len(entries), len(post), digest(post, entries))
		}
		mode := "map"
		if counting {
			mode = "counting"
		}
		if fixed {
			mode += ",fixed"
		}
		var ms runtime.MemStats
		runtime.ReadMemStats(&ms)
		fmt.Printf("go index(%s) %s extract_med=%.1fms invert_med=%.1fms heap_sys=%dMB\n",
			mode, summary, median(te), median(ti), ms.HeapSys>>20)

	case "fulltext":
		pattern := args[2]
		rnavDir := ondemand.HomeRnavDir(root)
		var tf, ti []float64
		var nf, ni int
		for i := 0; i < n; i++ {
			t := time.Now()
			m, _ := search.Fulltext(root, rnavDir, pattern)
			tf = append(tf, since(t))
			nf = len(m)

			t = time.Now()
			ni = indexedFulltext(root, rnavDir, pattern)
			ti = append(ti, since(t))
		}
		fmt.Printf("go fulltext %q: search.Fulltext %d hits med=%.1fms | index-driven %d hits med=%.1fms\n",
			pattern, nf, median(tf), ni, median(ti))
	default:
		fmt.Fprintln(os.Stderr, "unknown command", cmd)
		os.Exit(2)
	}
}

// indexedFulltext reads only the trigram candidates of the index plus the
// files rnav's dirty tracker says the index lags (new/edited since the last
// patch): what search.Fulltext could do after ensureIndex instead of walking
// the repo. A real change would also need the tick to put every stat-moved
// file in the tracker (today ContentFilter re-stats them per query).
func indexedFulltext(root, rnavDir, pattern string) int {
	cands, ok := store.Query(rnavDir, store.QueryTrigrams(strings.ToLower(pattern)))
	if !ok {
		return -1
	}
	seen := make(map[string]bool, len(cands))
	for _, c := range cands {
		seen[c] = true
	}
	for _, d := range staleness.OpenTracker(rnavDir, store.DirtyTrackerName).Dirty() {
		if rel, err := filepath.Rel(root, d); err == nil && !filepath.IsAbs(d) == false {
			d = rel
		}
		if !seen[d] {
			seen[d] = true
			cands = append(cands, d)
		}
	}
	pat := []byte(pattern)
	var hits atomic.Int64
	var next atomic.Int64
	var wg sync.WaitGroup
	for w := 0; w < runtime.NumCPU(); w++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			for {
				i := int(next.Add(1) - 1)
				if i >= len(cands) {
					return
				}
				data, err := os.ReadFile(filepath.Join(root, cands[i]))
				if err != nil || !bytes.Contains(data, pat) || walk.IsBinary(data) {
					continue
				}
				for _, line := range bytes.Split(data, []byte{'\n'}) {
					if bytes.Contains(line, pat) {
						hits.Add(1)
					}
				}
			}
		}()
	}
	wg.Wait()
	return int(hits.Load())
}

func invertCounting(perFile [][]store.Trigram) ([]byte, []store.TrigramEntry) {
	starts := make([]uint32, 1<<24+1)
	total := 0
	for _, tris := range perFile {
		total += len(tris)
		for _, t := range tris {
			starts[t.ToUint32()+1]++
		}
	}
	for i := 1; i <= 1<<24; i++ {
		starts[i] += starts[i-1]
	}
	cur := make([]uint32, 1<<24)
	copy(cur, starts[:1<<24])
	flat := make([]uint32, total)
	for id, tris := range perFile {
		for _, t := range tris {
			u := t.ToUint32()
			flat[cur[u]] = uint32(id)
			cur[u]++
		}
	}
	post := make([]byte, 0, total+total/4)
	var entries []store.TrigramEntry
	var tmp [5]byte
	for t := 0; t < 1<<24; t++ {
		a, b := starts[t], starts[t+1]
		if a == b {
			continue
		}
		off := uint64(len(post))
		prev := uint32(0)
		for _, id := range flat[a:b] {
			v := id - prev
			k := 0
			for v >= 0x80 {
				tmp[k] = byte(v) | 0x80
				v >>= 7
				k++
			}
			tmp[k] = byte(v)
			post = append(post, tmp[:k+1]...)
			prev = id
		}
		entries = append(entries, store.TrigramEntry{
			Tri:    store.Trigram{byte(t >> 16), byte(t >> 8), byte(t)},
			Count:  b - a,
			Offset: off,
		})
	}
	return post, entries
}

func digest(post []byte, entries []store.TrigramEntry) uint64 {
	h := uint64(0xcbf29ce484222325)
	eat := func(b []byte) {
		for _, x := range b {
			h ^= uint64(x)
			h *= 0x100000001b3
		}
	}
	eat(post)
	var b [16]byte
	for _, e := range entries {
		u := e.Tri.ToUint32()
		b[0], b[1], b[2], b[3] = byte(u), byte(u>>8), byte(u>>16), 0
		c := e.Count
		b[4], b[5], b[6], b[7] = byte(c), byte(c>>8), byte(c>>16), byte(c>>24)
		o := e.Offset
		for k := 0; k < 8; k++ {
			b[8+k] = byte(o >> (8 * k))
		}
		eat(b[:16])
	}
	return h
}
