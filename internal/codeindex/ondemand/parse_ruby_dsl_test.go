package ondemand

import (
	"fmt"
	"strings"
	"testing"
)

func rubySyms(src string) map[string]RubySymbol {
	out := map[string]RubySymbol{}
	for _, s := range ParseRuby([]byte(src)).Symbols {
		out[s.Name] = s
	}
	return out
}

func TestParseRuby_RailsDSL(t *testing.T) {
	src := `class Photo < ApplicationRecord
  belongs_to :user
  has_one :cover, class_name: "Image"
  has_many :comments, -> { order(:created_at) }, dependent: :destroy
  has_and_belongs_to_many :tags
  has_one_attached :image
  attribute :views, :integer, default: 0
  alias_attribute :title, :name
  scope :recent, -> { where("created_at > ?", 1.week.ago) }
  scope :visible, lambda {
    where(hidden: false)
  }
  scope(:published, -> do
    where(published: true)
  end)
  delegate :email, :name, to: :user
  delegate :url, to: :image, prefix: true
  delegate :size, to: :image, prefix: :img, allow_nil: true
  delegate :city,
           to: :address
  enum status: { draft: 0, live: 1 }, _prefix: true
  enum :kind, %i[photo video]
  enum :tier, free: 0, paid: 1, prefix: true
  define_method(:shout) { name.upcase }
  alias_method :to_s, :name

  def caption
    scope = "local"
    delegate = scope
  end
end

scope :not_in_a_class
`
	syms := rubySyms(src)
	want := map[string]struct {
		typ        string
		start, end int
	}{
		"user": {"field", 2, 2}, "cover": {"field", 3, 3}, "comments": {"field", 4, 4},
		"tags": {"field", 5, 5}, "image": {"field", 6, 6}, "views": {"field", 7, 7},
		"title": {"field", 8, 8}, "recent": {"method", 9, 9}, "visible": {"method", 10, 12},
		"published": {"method", 13, 15}, "email": {"method", 16, 16}, "name": {"method", 16, 16},
		"image_url": {"method", 17, 17}, "img_size": {"method", 18, 18}, "city": {"method", 19, 20},
		"status": {"field", 21, 21}, "draft": {"constant", 21, 21}, "live": {"constant", 21, 21},
		"kind": {"field", 22, 22}, "photo": {"constant", 22, 22}, "video": {"constant", 22, 22},
		"tier": {"field", 23, 23}, "free": {"constant", 23, 23}, "paid": {"constant", 23, 23},
		"shout": {"method", 24, 24}, "to_s": {"method", 25, 25}, "caption": {"method", 27, 30},
		"Photo": {"class", 1, 31},
	}
	for name, w := range want {
		s, ok := syms[name]
		if !ok {
			t.Errorf("missing symbol %q", name)
			continue
		}
		if s.Type != w.typ || s.StartLine != w.start || s.EndLine != w.end {
			t.Errorf("%s: got %s %d-%d, want %s %d-%d", name, s.Type, s.StartLine, s.EndLine, w.typ, w.start, w.end)
		}
		if name != "Photo" && s.Parent != 0 {
			t.Errorf("%s: parent = %d, want the class", name, s.Parent)
		}
	}
	for _, bad := range []string{"not_in_a_class", "prefix", "_prefix", "local", "url", "size", "dependent"} {
		if _, ok := syms[bad]; ok {
			t.Errorf("unexpected symbol %q", bad)
		}
	}
}

// Test blocks are symbols spanning their do…end, named the way the framework
// names them: Minitest `test "a b"` defines test_a_b.
func TestParseRuby_TestBlocks(t *testing.T) {
	src := `class ErrorsControllerTest < ActionDispatch::IntegrationTest
  test "JS error pages" do
    get "/?f=js"
    assert_response :success
  end

  test "can't  touch this" do
  end
end

RSpec.describe Photo do
  describe "#caption" do
    context "when empty" do
      it "returns nil" do
        items.each do |i|
          i.save
        end
      end
    end
  end
end
`
	syms := ParseRuby([]byte(src)).Symbols
	var got []string
	for _, s := range syms {
		got = append(got, fmt.Sprintf("%s %s %d-%d", s.Type, s.Name, s.StartLine, s.EndLine))
	}
	want := []string{
		"class ErrorsControllerTest 1-9",
		"method test_JS_error_pages 2-5",
		"method test_can't_touch_this 7-8",
		"block #caption 12-20",
		"block when empty 13-19",
		"method returns nil 14-18",
	}
	if strings.Join(got, "\n") != strings.Join(want, "\n") {
		t.Errorf("got\n%s\nwant\n%s", strings.Join(got, "\n"), strings.Join(want, "\n"))
	}
}
