package ondemand

import "testing"

func rubySyms(src string) map[string]RubySymbol {
	out := map[string]RubySymbol{}
	for _, s := range ParseRuby([]byte(src)).Symbols {
		out[s.Name] = s
	}
	return out
}

func TestParseRuby_DefineMethod(t *testing.T) {
	src := `class Photo
  define_method(:thumb) do |size|
    resize(size)
  end
  define_method :label, -> { name }
  alias_method :caption, :label
  scope :recent, -> { where(x: 1) }
  has_many :comments

  def after
  end
end

define_method(:top) { 1 }
`
	syms := rubySyms(src)
	for name, want := range map[string][2]int{
		"thumb":   {2, 4},
		"label":   {5, 5},
		"caption": {6, 6},
		"after":   {10, 11},
	} {
		s, ok := syms[name]
		if !ok {
			t.Errorf("missing symbol %q", name)
			continue
		}
		if s.Type != "method" || s.StartLine != want[0] || s.EndLine != want[1] {
			t.Errorf("%s = %s %d-%d, want method %d-%d", name, s.Type, s.StartLine, s.EndLine, want[0], want[1])
		}
	}
	// Framework DSLs are not the language's: rnav doesn't special-case them.
	// A top-level define_method has no receiver class to belong to.
	for _, name := range []string{"recent", "comments", "top"} {
		if _, ok := syms[name]; ok {
			t.Errorf("unexpected symbol %q", name)
		}
	}
	if c := syms["Photo"]; c.EndLine != 12 {
		t.Errorf("Photo ends at %d, want 12 (block stack unbalanced)", c.EndLine)
	}
}
