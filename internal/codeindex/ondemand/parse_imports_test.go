package ondemand

import "testing"

// TestSupportsImports_Coverage pins the language coverage matrix for the
// import graph: every parsed-language extension that has a parser in
// codeindex/ondemand must report SupportsImports == true. A regression here
// silently drops the language from the import graph (and therefore from
// caller-finding and popularity ranking).
func TestSupportsImports_Coverage(t *testing.T) {
	mustSupport := []string{
		".rb",
		".js", ".jsx", ".mjs", ".cjs",
		".ts", ".tsx", ".mts", ".cts",
		".go",
		".py", ".pyi",
		".rs",
		".java",
		".cs",
		".c", ".h", ".cc", ".cpp", ".cxx", ".hpp", ".hxx", ".hh",
		".kt", ".kts",
		".swift",
		".scala", ".sc",
		".php",
		".lua",
		".zig",
	}
	for _, ext := range mustSupport {
		if !SupportsImports(ext) {
			t.Errorf("SupportsImports(%q) = false, want true — language dropped from import graph", ext)
		}
	}

	mustNotSupport := []string{".md", ".txt", ".yaml", ".json", ""}
	for _, ext := range mustNotSupport {
		if SupportsImports(ext) {
			t.Errorf("SupportsImports(%q) = true, want false", ext)
		}
	}
}

// TestParseImports_NewLanguages exercises the languages that previously
// fell through the gap: their parsers existed but the dispatch in
// extractImportsForFile didn't list them, so the import graph was empty
// for these extensions.
func TestParseImports_NewLanguages(t *testing.T) {
	cases := []struct {
		name string
		path string
		src  string
		want string // one path that must show up in the result
	}{
		{
			name: "kotlin",
			path: "App.kt",
			src:  "package com.example\n\nimport kotlinx.coroutines.flow.Flow\n\nclass App\n",
			want: "kotlinx.coroutines.flow.Flow",
		},
		{
			name: "scala",
			path: "App.scala",
			src:  "package com.example\n\nimport akka.actor.ActorSystem\n\nclass App\n",
			want: "akka.actor.ActorSystem",
		},
		{
			name: "lua",
			path: "init.lua",
			src:  "local foo = require('foo.bar')\nlocal baz = require(\"baz.qux\")\n",
			want: "foo.bar",
		},
		{
			name: "zig",
			path: "main.zig",
			src:  "const std = @import(\"std\");\nconst utils = @import(\"utils.zig\");\n",
			want: "utils.zig",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			got := ParseImports(tc.path, []byte(tc.src))
			found := false
			for _, imp := range got {
				if imp.Raw == tc.want {
					found = true
					break
				}
			}
			if !found {
				t.Errorf("ParseImports(%s) missing %q; got %+v", tc.path, tc.want, got)
			}
		})
	}
}

// TestResolveImport_NewLanguages confirms each newly-supported language
// can map a raw import string back to a file in the suffix ondemand. The
// individual cases use the conventions documented in ResolveImport.
func TestResolveImport_NewLanguages(t *testing.T) {
	files := []string{
		"src/main/kotlin/com/example/App.kt",
		"src/main/scala/com/example/Service.scala",
		"app/Controllers/HomeController.cs",
		"app/Controllers/HomeController.php",
		"lib/foo/bar.lua",
		"lib/baz/init.lua",
		"src/utils.zig",
	}
	idx := BuildSuffixIndex(files)

	cases := []struct {
		name string
		raw  string
		ext  string
		want string
	}{
		{"kotlin", "com.example.App", ".kt", "src/main/kotlin/com/example/App.kt"},
		{"scala", "com.example.Service", ".scala", "src/main/scala/com/example/Service.scala"},
		{"csharp", "app.Controllers.HomeController", ".cs", "app/Controllers/HomeController.cs"},
		{"php", `app\Controllers\HomeController`, ".php", "app/Controllers/HomeController.php"},
		{"lua-file", "foo.bar", ".lua", "lib/foo/bar.lua"},
		{"lua-init", "baz", ".lua", "lib/baz/init.lua"},
		{"zig-literal", "utils.zig", ".zig", "src/utils.zig"},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			got := ResolveImport(idx, tc.raw, "", tc.ext)
			found := false
			for _, m := range got {
				if m == tc.want {
					found = true
					break
				}
			}
			if !found {
				t.Errorf("ResolveImport(%q, %q) missing %q; got %v", tc.raw, tc.ext, tc.want, got)
			}
		})
	}
}

// TestResolveImport_AliasExtensions checks that file-extension aliases
// (cxx/hxx/hh, mts/cts/mjs/cjs, pyi) route through the same resolver
// branch as their primary extension. The previous coverage gap was that
// hasImportPatterns didn't list these aliases at all.
func TestResolveImport_AliasExtensions(t *testing.T) {
	cases := []struct {
		name      string
		files     []string
		raw       string
		ext       string
		wantMatch string
	}{
		{
			name:      "cxx-alias",
			files:     []string{"include/foo/bar.hpp"},
			raw:       "foo/bar.hpp",
			ext:       ".cxx",
			wantMatch: "include/foo/bar.hpp",
		},
		{
			name:      "mjs-alias",
			files:     []string{"src/util.mjs"},
			raw:       "./util",
			ext:       ".mjs",
			wantMatch: "src/util.mjs",
		},
		{
			name:      "pyi-alias",
			files:     []string{"stubs/foo/bar.pyi"},
			raw:       "stubs.foo.bar",
			ext:       ".pyi",
			wantMatch: "stubs/foo/bar.pyi",
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			idx := BuildSuffixIndex(tc.files)
			got := ResolveImport(idx, tc.raw, "", tc.ext)
			found := false
			for _, m := range got {
				if m == tc.wantMatch {
					found = true
					break
				}
			}
			if !found {
				t.Errorf("ResolveImport(%q, %q) missing %q; got %v", tc.raw, tc.ext, tc.wantMatch, got)
			}
		})
	}
}
