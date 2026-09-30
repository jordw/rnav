package dispatch

import (
	"os"
	"path/filepath"
	"testing"
)

// An ERB loop tags its body; framework iteration (collection renders) is not
// a lexical loop and stays untagged.
func TestLoopTagger(t *testing.T) {
	dir := t.TempDir()
	files := map[string]string{
		"app/views/albums/index.html.erb": `<% @albums.each do |album| %>
  <%= album.photos.count %>
<% end %>
<%= render partial: "album_card",
           collection: @albums %>
<%= album_summary %>
`,
		"app/views/albums/show.html.erb":        "<%= render @album.photos %>\n",
		"app/views/albums/_album_card.html.erb": "<div><%= album_card.owner.name %></div>\n",
		"app/views/photos/_photo.html.erb":      "<%= photo.comments.size %>\n",
		"app/views/shared/_footer.html.erb":     "<%= Setting.first.footer %>\n",
	}
	for p, src := range files {
		full := filepath.Join(dir, p)
		if err := os.MkdirAll(filepath.Dir(full), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(full, []byte(src), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	t.Chdir(dir)
	lt := newLoopTagger()

	cases := []struct {
		file string
		line int
		col  int
		want string
	}{
		{"app/views/albums/index.html.erb", 2, 7, " [in loop: .each L1]"},
		{"app/views/albums/index.html.erb", 1, 4, ""}, // @albums: the receiver runs once
		{"app/views/albums/index.html.erb", 4, 5, ""},
		{"app/views/albums/index.html.erb", 6, 5, ""},
		{"app/views/albums/_album_card.html.erb", 1, 10, ""},
	}
	for _, c := range cases {
		got := lt.at(c.file, c.line, []int{c.col}).tag()
		if got != c.want {
			t.Errorf("%s:%d = %q, want %q", c.file, c.line, got, c.want)
		}
	}
}

func TestMatchColumns(t *testing.T) {
	cols := matchColumns([]string{".comments"}, false, false)("  photos.each { |p| p.comments }")
	if len(cols) != 1 || cols[0] != 22 {
		t.Errorf("literal columns = %v, want [22]", cols)
	}
	cols = matchColumns([]string{`\.where\(`}, true, false)("A.where(x).where(y)")
	if len(cols) != 2 || cols[0] != 2 || cols[1] != 11 {
		t.Errorf("regex columns = %v, want [2 11]", cols)
	}
}
