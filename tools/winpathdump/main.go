// Command winpathdump prints Go's Windows path/filepath results (Clean, Join,
// Rel, Dir, Base, IsAbs, VolumeName, toNorm) for every line of its input, so
// rust/crates/rnav/src/gopath.rs is checked against Go on any host:
//
//	go run ./tools/winpathdump < rust/crates/rnav/testdata/winpath.in > rust/crates/rnav/testdata/winpath.golden
//	go run ./tools/winpathdump -unix < rust/crates/rnav/testdata/winpath.in > rust/crates/rnav/testdata/unixpath.golden
//
// Input: one case per line, fields separated by " | ": `clean | p`,
// `join | a | b ...`, `rel | base | targ`, `dir | p`, `base | p`,
// `isabs | p`, `vol | p`, `tonorm | p`. Output: the input line, " => ", the
// result (`!err` where Go returns an error, `!hang` where it never
// returns). It changes no rnav behaviour.
package main

import (
	"bufio"
	"flag"
	"fmt"
	"os"
	"strings"
	"time"

	"github.com/jordw/rnav/tools/winpathdump/unixpath"
)

func main() {
	unix := flag.Bool("unix", false, "Go's Unix path code (unixpath, as on Linux and macOS) instead of the Windows code")
	flag.Parse()
	clean, join, rel, dir, base, isAbs, vol := Clean, join, Rel, Dir, Base, IsAbs, VolumeName
	if *unix {
		clean, rel, dir, base, isAbs, vol = unixpath.Clean, unixpath.Rel, unixpath.Dir, unixpath.Base, unixpath.IsAbs, unixpath.VolumeName
		join = func(e []string) string { return unixpath.Join(e...) }
	}
	sc := bufio.NewScanner(os.Stdin)
	w := bufio.NewWriter(os.Stdout)
	defer w.Flush()
	// toNorm's normBase, as Go's TestToNorm stubs it: the last element upper-cased.
	upper := func(p string) (string, error) {
		i := strings.LastIndexAny(p, `\`)
		return strings.ToUpper(p[i+1:]), nil
	}
	for sc.Scan() {
		line := sc.Text()
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		parts := strings.Split(line, " | ")
		f := append(parts[:len(parts):len(parts)], "", "") // missing fields read as ""
		var out string
		switch f[0] {
		case "clean":
			out = clean(f[1])
		case "join":
			out = join(parts[1:])
		case "rel":
			// Go's Rel never returns for some UNC bases (`\\host\share` against
			// `\\host\share\..`): such a case prints !hang.
			ch := make(chan string, 1)
			go func(a, b string) {
				r, err := rel(a, b)
				if err != nil {
					r = "!err"
				}
				ch <- r
			}(f[1], f[2])
			select {
			case out = <-ch:
			case <-time.After(time.Second):
				out = "!hang"
			}
		case "dir":
			out = dir(f[1])
		case "base":
			out = base(f[1])
		case "isabs":
			out = fmt.Sprint(isAbs(f[1]))
		case "vol":
			out = vol(f[1])
		case "tonorm":
			if *unix {
				continue
			}
			r, err := toNorm(f[1], upper)
			if err != nil {
				r = "!err"
			}
			out = r
		default:
			fmt.Fprintln(os.Stderr, "winpathdump: unknown op", f[0])
			os.Exit(2)
		}
		fmt.Fprintf(w, "%s => %s\n", line, out)
	}
}
