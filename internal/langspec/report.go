package langspec

// LanguageRow is the per-language record for capability reports. It's
// what rnav status --languages emits (one row per registry entry) and
// what error-message helpers consult for human-readable summaries.
type LanguageRow struct {
	ID           string   `json:"id"`
	DisplayName  string   `json:"display_name"`
	Extensions   []string `json:"extensions"`
	Capabilities []string `json:"capabilities"`
	EvalTier     string   `json:"eval_tier"`
	Limitations  []string `json:"limitations,omitempty"`
}

// Report returns one LanguageRow per registry entry in registry order.
// The Capabilities slice contains short tags ("symbols", "imports",
// "scope", "same-file-rename", "cross-file-rename", "refs-to") for
// every feature with a true flag — easy to render as a comma-joined
// column or to filter in JSON output.
func Report() []LanguageRow {
	out := make([]LanguageRow, 0, len(Registry))
	for i := range Registry {
		c := &Registry[i]
		exts := append([]string(nil), c.Extensions...)
		caps := capTags(c)
		var lims []string
		if len(c.KnownLimitations) > 0 {
			lims = append([]string(nil), c.KnownLimitations...)
		}
		out = append(out, LanguageRow{
			ID:           c.ID,
			DisplayName:  c.DisplayName,
			Extensions:   exts,
			Capabilities: caps,
			EvalTier:     c.EvalTier,
			Limitations:  lims,
		})
	}
	return out
}

// capTags returns the short feature tags that c has enabled, in a
// fixed order so report output is stable across renders.
func capTags(c *Capability) []string {
	var caps []string
	if c.ParseSymbols {
		caps = append(caps, "symbols")
	}
	if c.ParseImports {
		caps = append(caps, "imports")
	}
	if c.Scope {
		caps = append(caps, "scope")
	}
	if c.SameFileRename {
		caps = append(caps, "same-file-rename")
	}
	if c.CrossFileRename {
		caps = append(caps, "cross-file-rename")
	}
	if c.RefsTo {
		caps = append(caps, "refs-to")
	}
	return caps
}

// SupportedCapabilities returns the short feature tags a language has
// enabled. Convenience wrapper for callers that want the same tag list
// the report uses, but for one specific language.
func SupportedCapabilities(c *Capability) []string {
	if c == nil {
		return nil
	}
	return capTags(c)
}

// UnsupportedReason returns a human-readable reason why path's language
// does not support the named capability ("rename" / "refs-to" /
// "scope" / "imports" / "symbols"), suitable for an error message.
// Returns "" if the capability IS supported (caller should not error).
//
// The shape of the message is "<lang> supports <X, Y, Z> but not
// <capability>", so callers can use it verbatim or wrap it.
func UnsupportedReason(path, capability string) string {
	c := ByPath(path)
	if c == nil {
		// Caller should keep its existing "unsupported" message — we
		// only enrich when a language IS registered but lacks the
		// requested capability, which is the case worth surfacing.
		return ""
	}
	if has(c, capability) {
		return ""
	}
	caps := capTags(c)
	if len(caps) == 0 {
		return c.DisplayName + " has no capabilities registered"
	}
	return c.DisplayName + " supports " + joinHuman(caps) + " but not " + capability
}

// has reports whether c has the named capability turned on. Names match
// the tags emitted by capTags.
func has(c *Capability, capability string) bool {
	switch capability {
	case "symbols":
		return c.ParseSymbols
	case "imports":
		return c.ParseImports
	case "scope":
		return c.Scope
	case "same-file-rename":
		return c.SameFileRename
	case "cross-file-rename":
		return c.CrossFileRename
	case "rename":
		// Convenience alias: rename gate looks at SameFileRename. Cross-file
		// rename is a separate, stricter capability.
		return c.SameFileRename
	case "refs-to":
		return c.RefsTo
	}
	return false
}

// joinHuman renders a slice as "a", "a and b", or "a, b, and c".
func joinHuman(items []string) string {
	switch len(items) {
	case 0:
		return ""
	case 1:
		return items[0]
	case 2:
		return items[0] + " and " + items[1]
	}
	out := ""
	for i, s := range items {
		switch {
		case i == 0:
			out = s
		case i == len(items)-1:
			out += ", and " + s
		default:
			out += ", " + s
		}
	}
	return out
}
