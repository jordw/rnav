// Command classifydump is the Go side of the differential oracle for the
// Rust port of the comment/string classifier and occurrence finder
// (rust/crates/refs, rust/SPIKE-step3-refs.md). Test tooling only.
//
// It reads paths on stdin, one per line, and prints one line per file:
//
//	{"f":path,"l":lang,"k":known,"r":[[start,end,class,open],…]}
//
// (byte ranges; class 1 comment, 2 string; everything else is code). With
// -occ N it then prints, for up to N names picked from the file's own
// identifiers (pickNames) plus "" and "zz9_absent", the word-bounded and substring occurrences:
//
//	{"f":path,"n":name,"w":[[line,col,byte,class,suspect,text],…],"s":[…]}
//
// Strings are escaped byte by byte, so bytes that are not UTF-8 compare
// exactly. The Rust twin is rust/crates/refs/src/bin/classifydump.rs.
package main

import (
	"bufio"
	"flag"
	"fmt"
	"os"
	"strings"

	"github.com/jordw/rnav/internal/refs"
)

func main() {
	occ := flag.Int("occ", 0, "names per file to dump occurrences for")
	occMax := flag.Int("occmax", 0, "with -occ: skip occurrences in files larger than this many bytes (0: no limit); each hit copies its line, so a big minified file costs hits x line bytes")
	flag.Parse()
	w := bufio.NewWriterSize(os.Stdout, 1<<20)
	defer w.Flush()
	sc := bufio.NewScanner(os.Stdin)
	sc.Buffer(make([]byte, 1<<20), 1<<20)
	for sc.Scan() {
		p := sc.Text()
		if p == "" {
			continue
		}
		src, err := os.ReadFile(p)
		if err != nil {
			fmt.Fprintf(w, "{\"f\":%s,\"err\":1}\n", q(p))
			continue
		}
		name, known, rs := refs.DumpRanges(p, src)
		k := 0
		if known {
			k = 1
		}
		fmt.Fprintf(w, "{\"f\":%s,\"l\":%s,\"k\":%d,\"r\":[", q(p), q(name), k)
		for i, r := range rs {
			if i > 0 {
				w.WriteByte(',')
			}
			fmt.Fprintf(w, "[%d,%d,%d,%d]", r[0], r[1], r[2], r[3])
		}
		w.WriteString("]}\n")
		if *occ > 0 && (*occMax == 0 || len(src) <= *occMax) {
			for _, n := range append(pickNames(src, *occ), "", "zz9_absent") {
				fmt.Fprintf(w, "{\"f\":%s,\"n\":%s,\"w\":", q(p), q(n))
				dumpOcc(w, refs.DumpScan(p, src, n, false))
				sub := n
				if len(sub) > 3 {
					sub = sub[:3]
				}
				fmt.Fprintf(w, ",\"sp\":%s,\"s\":", q(sub))
				dumpOcc(w, refs.DumpScan(p, src, sub, true))
				w.WriteString("}\n")
			}
		}
	}
}

func dumpOcc(w *bufio.Writer, os []refs.Occurrence) {
	w.WriteByte('[')
	for i, o := range os {
		if i > 0 {
			w.WriteByte(',')
		}
		s := 0
		if o.Suspect {
			s = 1
		}
		fmt.Fprintf(w, "[%d,%d,%d,%d,%d,%s]", o.Line, o.Col, o.Byte, int(o.Class), s, q(o.Text))
	}
	w.WriteByte(']')
}

// pickNames: the file's distinct identifiers (maximal runs of [A-Za-z0-9_]
// not starting with a digit) in order of first appearance; all of them if
// there are at most n, else n spread evenly (index k*len/n).
func pickNames(src []byte, n int) []string {
	var all []string
	seen := map[string]bool{}
	isID := func(c byte) bool {
		return c == '_' || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9')
	}
	for i := 0; i < len(src); {
		if !isID(src[i]) {
			i++
			continue
		}
		j := i
		for j < len(src) && isID(src[j]) {
			j++
		}
		if !(src[i] >= '0' && src[i] <= '9') {
			s := string(src[i:j])
			if !seen[s] {
				seen[s] = true
				all = append(all, s)
			}
		}
		i = j
	}
	if len(all) <= n {
		return all
	}
	out := make([]string, n)
	for k := range out {
		out[k] = all[k*len(all)/n]
	}
	return out
}

// q quotes s for the dump: printable ASCII as is (with \" and \\), every
// other byte as \u00XX.
func q(s string) string {
	var b strings.Builder
	b.WriteByte('"')
	for i := 0; i < len(s); i++ {
		c := s[i]
		switch {
		case c == '"' || c == '\\':
			b.WriteByte('\\')
			b.WriteByte(c)
		case c >= 0x20 && c < 0x7f:
			b.WriteByte(c)
		default:
			fmt.Fprintf(&b, "\\u%04x", c)
		}
	}
	b.WriteByte('"')
	return b.String()
}
