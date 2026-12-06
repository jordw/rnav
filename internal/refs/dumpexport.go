package refs

// Test tooling only: the hooks cmd/classifydump (the Go side of the Rust
// port's differential oracle, rust/SPIKE-step3-refs.md) needs. No caller in
// rnav itself.

// DumpRanges returns langFor(path)'s name, whether it is a known language,
// and classifiedRanges(src) as [start, end, class, open] rows.
func DumpRanges(path string, src []byte) (string, bool, [][4]int) {
	lg := langFor(path)
	rs := classifiedRanges(src, lg)
	out := make([][4]int, len(rs))
	for i, r := range rs {
		open := 0
		if r.open {
			open = 1
		}
		out[i] = [4]int{r.start, r.end, int(r.class), open}
	}
	return lg.name, lg.known, out
}

// DumpScan is scanFile (or scanFileSubstring) on one file.
func DumpScan(path string, src []byte, name string, substring bool) []Occurrence {
	if substring {
		return scanFileSubstring(path, src, name)
	}
	return scanFile(path, src, name)
}
