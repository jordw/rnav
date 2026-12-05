// Command coredump runs rnav's generated edit core (internal/editcore) on
// cases read from stdin, one per line, and prints one result line each. It is
// the Go side of the Rust spike's core-level differential test
// (rust/crates/editcore/difftest/core_diff.py); it changes no rnav behaviour.
//
//	S <data> <n> (<start> <stop> <repl> <closeGap 0|1>)*n   splice.Splice
//	M <mask> <classes,comma,separated|-> <id>               mask.CheckMask, mask.Accepted
//	F <n> (<file> <offset> <len> <repl>)*n                  fingerprint.Preimage
//
// Byte strings are hex, "-" for empty.
package main

import (
	"bufio"
	"encoding/hex"
	"fmt"
	"os"
	"strconv"
	"strings"

	"github.com/jordw/rnav/internal/editcore/rnavcore/fingerprint"
	"github.com/jordw/rnav/internal/editcore/rnavcore/mask"
	"github.com/jordw/rnav/internal/editcore/rnavcore/splice"
	"github.com/jordw/rnav/internal/editcore/rt"
)

func unhex(s string) []byte {
	if s == "-" {
		return []byte{}
	}
	b, err := hex.DecodeString(s)
	if err != nil {
		panic(err)
	}
	return b
}

func hx(b []byte) string {
	if len(b) == 0 {
		return "-"
	}
	return hex.EncodeToString(b)
}

func num(s string) rt.Nat {
	n, err := strconv.ParseUint(s, 10, 64)
	if err != nil {
		panic(err)
	}
	return rt.NatOf(n)
}

func main() {
	in := bufio.NewScanner(os.Stdin)
	in.Buffer(make([]byte, 1<<20), 1<<28)
	out := bufio.NewWriter(os.Stdout)
	defer out.Flush()
	for in.Scan() {
		f := strings.Fields(in.Text())
		switch f[0] {
		case "S":
			data := unhex(f[1])
			n, _ := strconv.Atoi(f[2])
			es := make([]splice.Edit, n)
			for i := 0; i < n; i++ {
				g := f[3+4*i:]
				es[i] = splice.Edit{Start: num(g[0]), Stop: num(g[1]), Repl: unhex(g[2]), CloseGap: g[3] == "1"}
			}
			res := splice.Splice(data, es)
			if !res.IsError() {
				fmt.Fprintln(out, "OK", hx(res.Value()))
				continue
			}
			switch e := res.Err().(type) {
			case splice.SpliceErrorOutOfRange:
				fmt.Fprintln(out, "RANGE", e.Start, e.Stop, e.Len)
			case splice.SpliceErrorOverlap:
				fmt.Fprintln(out, "OVERLAP", e.Start, e.Stop, e.NextStart, e.NextStop)
			}
		case "M":
			m := unhex(f[1])
			var classes []string
			if f[2] != "-" {
				classes = strings.Split(f[2], ",")
			}
			r := mask.CheckMask(m, classes)
			s := "NONE"
			if r.IsSome() {
				switch e := r.Value().(type) {
				case mask.MaskErrorBadChar:
					s = fmt.Sprint("BADCHAR ", e.Pos)
				case mask.MaskErrorTooLong:
					s = fmt.Sprint("TOOLONG ", e.Votes, " ", e.Cands)
				case mask.MaskErrorShortOfCode:
					s = fmt.Sprint("SHORT ", e.Votes, " ", e.NCode)
				}
			}
			fmt.Fprintln(out, s, mask.Accepted(m, num(f[3])))
		case "F":
			n, _ := strconv.Atoi(f[1])
			hs := make([]fingerprint.FpHunk, n)
			for i := 0; i < n; i++ {
				g := f[2+4*i:]
				hs[i] = fingerprint.FpHunk{File: unhex(g[0]), Offset: num(g[1]), Len: num(g[2]), Repl: unhex(g[3])}
			}
			fmt.Fprintln(out, hx(fingerprint.Preimage(hs)))
		}
	}
}
