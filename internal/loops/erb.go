package loops

import "strings"

// erbToRuby blanks everything outside ERB code tags, byte for byte, so the
// Ruby scanner sees only the template's code at its original line and column.
// Each tag ends in `;` — a tag boundary ends a statement — and the markup in
// between (including any `each do` in prose or <script>) turns into spaces.
// <%# comments %> and <%% literals %> are blanked with the markup.
func erbToRuby(src []byte) []byte {
	out := make([]byte, len(src))
	for i, b := range src {
		if b == '\n' {
			out[i] = '\n'
		} else {
			out[i] = ' '
		}
	}
	s := string(src)
	pos := 0
	for {
		i := strings.Index(s[pos:], "<%")
		if i < 0 {
			break
		}
		start := pos + i + 2
		j := strings.Index(s[start:], "%>")
		end := len(s)
		if j >= 0 {
			end = start + j
		}
		next := end
		if j >= 0 {
			next = end + 2
		}
		if start < len(s) && (s[start] == '#' || s[start] == '%') {
			pos = next
			continue
		}
		k := start
		for k < end && (s[k] == '=' || s[k] == '-') {
			k++
		}
		copy(out[k:end], src[k:end])
		if end > k && src[end-1] == '-' { // -%> trim marker
			out[end-1] = ' '
		}
		if end < len(out) {
			out[end] = ';'
		}
		pos = next
		if pos >= len(s) {
			break
		}
	}
	return out
}

// erbRenders marks the lines of every tag whose code is a collection render.
func erbRenders(src []byte) map[int]bool {
	s := string(src)
	if !strings.Contains(s, "render") {
		return nil
	}
	var out map[int]bool
	line, pos := 1, 0
	for {
		i := strings.Index(s[pos:], "<%")
		if i < 0 {
			break
		}
		line += strings.Count(s[pos:pos+i], "\n")
		start := pos + i + 2
		j := strings.Index(s[start:], "%>")
		end := len(s)
		if j >= 0 {
			end = start + j
		}
		code := s[start:end]
		first := line
		line += strings.Count(code, "\n")
		if !strings.HasPrefix(code, "#") && !strings.HasPrefix(code, "%") &&
			isCollectionRender(strings.TrimSuffix(strings.TrimSpace(strings.ReplaceAll(code, "\n", " ")), "-")+" %>") {
			if out == nil {
				out = map[int]bool{}
			}
			for l := first; l <= line; l++ {
				out[l] = true
			}
		}
		pos = end
		if j >= 0 {
			pos = end + 2
		}
		if pos >= len(s) {
			break
		}
	}
	return out
}
