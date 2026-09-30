package structedit

import (
	"fmt"
	"strconv"
	"strings"
)

// seg is one path step: a map key, a list index, or (bracketed, non-numeric)
// a name that is a key in a map and a named item — name: / id: — in a list.
type seg struct {
	key     string
	index   int
	isIndex bool
	bracket bool
}

// ParsePath splits a path: dotted keys, [n] indices, and quoted keys for names
// holding dots or spaces — a."b.c".d, a["b.c"], steps[Verify rollout]. The
// bracket form follows the YAML path addresses focus prints, so a handle read
// from `rnav focus` can be pasted straight back in.
func parsePath(s string) ([]seg, error) {
	s = strings.TrimPrefix(s, "$")
	if s == "" || s == "." {
		return nil, fmt.Errorf("empty path")
	}
	var segs []seg
	i := 0
	if s[0] == '.' {
		i++
	}
	for i < len(s) {
		switch c := s[i]; {
		case c == '[':
			j := i + 1
			var sg seg
			if j < len(s) && (s[j] == '"' || s[j] == '\'') {
				end := quoteEnd(s, j+1, s[j])
				if end < 0 || end+1 >= len(s) || s[end+1] != ']' {
					return nil, fmt.Errorf("path %q: unterminated [%c…%c] at byte %d", s, s[j], s[j], i)
				}
				sg = seg{key: unquote(s[j : end+1]), bracket: true}
				i = end + 2
			} else {
				end := strings.IndexByte(s[j:], ']')
				if end < 0 {
					return nil, fmt.Errorf("path %q: unclosed [ at byte %d", s, i)
				}
				inner := s[j : j+end]
				if inner == "" {
					return nil, fmt.Errorf("path %q: empty [] at byte %d", s, i)
				}
				if n, err := strconv.Atoi(inner); err == nil {
					if n < 0 {
						return nil, fmt.Errorf("path %q: negative index [%d]", s, n)
					}
					sg = seg{key: inner, index: n, isIndex: true, bracket: true}
				} else {
					sg = seg{key: inner, bracket: true}
				}
				i = j + end + 1
			}
			segs = append(segs, sg)
		case c == '.':
			i++
			if i >= len(s) || s[i] == '.' || s[i] == '[' {
				return nil, fmt.Errorf("path %q: empty key at byte %d", s, i)
			}
			i = readKey(s, i, &segs)
			if i < 0 {
				return nil, fmt.Errorf("path %q: unterminated quoted key", s)
			}
		default:
			if len(segs) > 0 {
				return nil, fmt.Errorf("path %q: want '.' or '[' at byte %d", s, i)
			}
			i = readKey(s, i, &segs)
			if i < 0 {
				return nil, fmt.Errorf("path %q: unterminated quoted key", s)
			}
		}
	}
	return segs, nil
}

func readKey(s string, i int, segs *[]seg) int {
	if s[i] == '"' || s[i] == '\'' {
		end := quoteEnd(s, i+1, s[i])
		if end < 0 {
			return -1
		}
		*segs = append(*segs, seg{key: unquote(s[i : end+1])})
		return end + 1
	}
	j := i
	for j < len(s) && s[j] != '.' && s[j] != '[' {
		j++
	}
	*segs = append(*segs, seg{key: s[i:j]})
	return j
}

// formatPath renders segs back into path syntax (for messages).
func formatPath(segs []seg) string {
	var b strings.Builder
	for i, s := range segs {
		switch {
		case s.isIndex && s.key != "":
			fmt.Fprintf(&b, "[%s]", s.key)
		case s.isIndex:
			fmt.Fprintf(&b, "[%d]", s.index)
		case s.bracket:
			if s.key == "" || strings.ContainsAny(s.key, "[]\"'") {
				fmt.Fprintf(&b, "[%s]", strconv.Quote(s.key))
			} else {
				fmt.Fprintf(&b, "[%s]", s.key)
			}
		default:
			if i > 0 {
				b.WriteByte('.')
			}
			if s.key == "" || strings.ContainsAny(s.key, ".[]\"' ") {
				b.WriteString(strconv.Quote(s.key))
			} else {
				b.WriteString(s.key)
			}
		}
	}
	return b.String()
}
