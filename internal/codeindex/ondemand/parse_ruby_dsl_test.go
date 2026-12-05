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
	// Library calls get only the generic "declared" kind (see
	// TestParseRuby_SymbolDecl), never a method/field kind of their own. A
	// top-level define_method has no receiver class to belong to.
	for name, typ := range map[string]string{"recent": "declared", "comments": "declared", "top": ""} {
		if s, ok := syms[name]; typ == "" && ok || typ != "" && s.Type != typ {
			t.Errorf("%s = %+v, want type %q", name, s, typ)
		}
	}
	if c := syms["Photo"]; c.EndLine != 12 {
		t.Errorf("Photo ends at %d, want 12 (block stack unbalanced)", c.EndLine)
	}
}

func TestParseRuby_SymbolDecl(t *testing.T) {
	src := `class Photo < Base
  has_many :comments, -> { order(:id) }, dependent: :destroy
  delegate :url, :size, to: :image
  const(:width, Integer)
  alias :caption :title
  private :helper
  validates_presence_of :title
  record.save :now
  x = foo :bar
  self.table :t
  a_label :sym

  def helper
    run :not_a_decl
  end
end

has_one :top_level
`
	got := map[string]RubySymbol{}
	for _, s := range ParseRuby([]byte(src)).Symbols {
		if s.Type == "declared" {
			got[s.Name] = s
		}
	}
	want := map[string]int{
		"comments": 2, "url": 3, "size": 3, "width": 4, "caption": 5,
		"title": 7, // validates_presence_of: a reference, but lexically identical — refs tags it decl, not def
		"sym":   11,
	}
	for name, line := range want {
		if s, ok := got[name]; !ok || s.StartLine != line {
			t.Errorf("declared %q: got %+v, want line %d", name, s, line)
		}
	}
	for name := range got {
		if _, ok := want[name]; !ok {
			t.Errorf("unexpected declared %q", name)
		}
	}
	if s := rubySyms(src)["helper"]; s.Type != "method" || s.StartLine != 13 || s.EndLine != 15 {
		t.Errorf("helper = %+v (block stack unbalanced?)", s)
	}
}

func TestParseRuby_SymbolDeclNotInBlocks(t *testing.T) {
	src := `class PhotosTest < Test
  fixtures :photos
  test "shows" do
    assert_response :success
  end
  setup do
    sign_in :admin
  end
end
`
	var got []string
	for _, s := range ParseRuby([]byte(src)).Symbols {
		if s.Type == "declared" {
			got = append(got, s.Name)
		}
	}
	if len(got) != 1 || got[0] != "photos" {
		t.Errorf("declared = %v, want [photos]", got)
	}
}
