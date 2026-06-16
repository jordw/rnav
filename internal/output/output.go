// Package output holds rnav's output helpers. For now it carries only the
// repo-root path helpers that internal/edit needs for diff labels; the budgeted
// JSON+body renderers (DESIGN.md §5 transport) are built fresh against the v2
// command surface, not ported from rnav's per-command renderers.
package output

import (
	"strings"
	"sync/atomic"
)

// rootPtr is the CLI-process repo root used by Rel as a fallback. Stored via
// atomic.Pointer so parallel callers don't race on it.
var rootPtr atomic.Pointer[string]

// SetRoot updates the process-level repo root used by Rel.
func SetRoot(r string) { rootPtr.Store(&r) }

// Rel converts an absolute path to a repo-relative path using the global root
// set by SetRoot. Multi-root callers should use RelFor.
func Rel(abs string) string {
	var r string
	if p := rootPtr.Load(); p != nil {
		r = *p
	}
	return RelFor(r, abs)
}

// RelFor converts an absolute path to a repo-relative path against an explicit
// root.
func RelFor(root, abs string) string {
	if root != "" && strings.HasPrefix(abs, root+"/") {
		return abs[len(root)+1:]
	}
	return abs
}
