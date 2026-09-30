package loops

import "strings"

// scanPython finds `for` / `while` / `async for` loops by indentation: the
// body is every following line indented deeper than the header (blank and
// comment lines don't end it). Triple-quoted strings are skipped so a
// docstring that says "for x in y:" isn't a loop. Comprehensions are not
// tracked.
func scanPython(src []byte) []Loop {
	lines := strings.Split(string(src), "\n")
	inTriple := ""
	var loops []Loop
	for i := 0; i < len(lines); i++ {
		line := strings.TrimRight(lines[i], "\r")
		if inTriple != "" {
			if strings.Contains(line, inTriple) {
				inTriple = ""
			}
			continue
		}
		t := strings.TrimLeft(line, " \t")
		indent := len(line) - len(t)
		if q := openTriple(t); q != "" {
			inTriple = q
			continue
		}
		kw := ""
		for _, k := range []string{"for ", "while ", "async for "} {
			if strings.HasPrefix(t, k) {
				kw = strings.TrimSpace(strings.TrimPrefix(k, "async "))
				break
			}
		}
		if kw == "" {
			continue
		}
		// The header may wrap; it ends at the first line ending in ':'.
		h := i
		for h < len(lines) && h-i < 6 && !strings.HasSuffix(stripPyComment(lines[h]), ":") {
			if colon := strings.Index(lines[h], ": "); colon >= 0 && h == i && bracketsBalanced(lines[h][:colon]) {
				break // one-liner `for x in y: body`
			}
			h++
		}
		if h >= len(lines) || h-i >= 6 {
			continue
		}
		loop := Loop{Kind: kw, Line: i + 1, Col: indent + 1, EndLine: h + 1, EndCol: len(lines[h]) + 1}
		if !strings.HasSuffix(stripPyComment(lines[h]), ":") { // one-liner
			loops = append(loops, loop)
			continue
		}
		for j := h + 1; j < len(lines); j++ {
			l := strings.TrimRight(lines[j], "\r")
			bt := strings.TrimLeft(l, " \t")
			if bt == "" || strings.HasPrefix(bt, "#") {
				continue
			}
			if len(l)-len(bt) <= indent {
				break
			}
			loop.EndLine, loop.EndCol = j+1, len(l)+1
		}
		loops = append(loops, loop)
	}
	return loops
}

// openTriple reports the triple quote a line opens and leaves unclosed.
func openTriple(t string) string {
	for _, q := range []string{`"""`, `'''`} {
		if n := strings.Count(t, q); n%2 == 1 {
			return q
		}
	}
	return ""
}

func stripPyComment(l string) string {
	if i := strings.Index(l, " #"); i >= 0 {
		l = l[:i]
	}
	return strings.TrimRight(l, " \t\r")
}

func bracketsBalanced(s string) bool {
	d := 0
	for _, c := range s {
		switch c {
		case '(', '[', '{':
			d++
		case ')', ']', '}':
			d--
		}
	}
	return d == 0
}
