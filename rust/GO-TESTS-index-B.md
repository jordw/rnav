# Go tests → Rust: index side, part B (parsers kotlin…zig, signatures, lexkit)

One row per Go test file. Parser tests check each parser's raw result
(`parsers::<lang>::parse_<lang>`), not the SymbolInfo adapter: Ruby's modules
stay "module", ERB/YAML outlines come from `parse_erb`/`parse_yaml`. Every
literal of these files is also in the symdump golden corpus, but that only
freezes Go's output; the assertions themselves (types, names, lines,
parents, imports, "no spurious symbol") are ported here. Shared helpers:
`rust/crates/parsers/tests/bsupport/mod.rs`.

| Go file | what it tests | where it went |
|---|---|---|
| internal/codeindex/ondemand/parse_kotlin_test.go | Kotlin symbols/imports, raw strings, sealed interface | rust/crates/parsers/tests/go_kotlin.rs: `parse_kotlin_fixture`, `parse_kotlin_raw_string`, `parse_kotlin_sealed_interface` |
| internal/codeindex/ondemand/parse_java_test.go | Java symbols/imports, record components | rust/crates/parsers/tests/go_java.rs: `parse_java_fixture`, `parse_java_record_components` |
| internal/codeindex/ondemand/parse_csharp_test.go | C# symbols/imports | rust/crates/parsers/tests/go_csharp.rs: `parse_csharp_fixture` |
| internal/codeindex/ondemand/parse_rust_test.go | Rust symbols/imports | rust/crates/parsers/tests/go_rust.rs: `parse_rust_fixture` |
| internal/codeindex/ondemand/parse_ruby_test.go | Ruby symbols (raw "module"), imports, Data.define/Struct.new members | rust/crates/parsers/tests/go_ruby.rs: `parse_ruby_fixture`, `parse_ruby_value_class_members` |
| internal/codeindex/ondemand/parse_ruby_dsl_test.go | define_method/alias_method, "declared" symbol DSL calls | rust/crates/parsers/tests/go_ruby.rs: `parse_ruby_define_method`, `parse_ruby_symbol_decl`, `parse_ruby_symbol_decl_not_in_blocks` |
| internal/codeindex/ondemand/parse_erb_test.go | ERB outline; unclosed blocks and junk input don't panic | rust/crates/parsers/tests/go_erb.rs: `parse_erb_template`, `parse_erb_unclosed_and_junk` (junk also through `parsers::parse("x.html.erb")`) |
| internal/codeindex/ondemand/parse_php_test.go | PHP symbols/imports, property declaration shapes | rust/crates/parsers/tests/go_php.rs: `parse_php_fixture`, `parse_php_property_decl_shapes` |
| internal/codeindex/ondemand/parse_lua_test.go | Lua symbols/imports, long-bracket comments, a.b.c names, require forms | rust/crates/parsers/tests/go_lua.rs: `parse_lua_fixture`, `parse_lua_long_string_comment`, `parse_lua_module_dot`, `parse_lua_require_variants` |
| internal/codeindex/ondemand/parse_scala_test.go | Scala symbols/imports | rust/crates/parsers/tests/go_scala.rs: `parse_scala_fixture` |
| internal/codeindex/ondemand/parse_swift_test.go | Swift symbols/imports | rust/crates/parsers/tests/go_swift.rs: `parse_swift_fixture` |
| internal/codeindex/ondemand/parse_yaml_test.go | YAML key/item outline: workflow, multi-doc dedup, flow/quoted spans, top-level sequence, CRLF/anchors/tags, depth bound, junk | rust/crates/parsers/tests/go_yaml.rs: `parse_yaml_workflow`, `parse_yaml_multi_document_dedup`, `parse_yaml_flow_and_quoted_spanning_lines`, `parse_yaml_top_level_sequence`, `parse_yaml_edge_syntax`, `parse_yaml_depth_bound`, `parse_yaml_no_panic_on_junk` |
| internal/codeindex/ondemand/parse_zig_test.go | Zig symbols/imports, pub fn, @import forms, nested fn | rust/crates/parsers/tests/go_zig.rs: `parse_zig_fixture`, `parse_zig_pub_fn`, `parse_zig_imports`, `parse_zig_nested_fn_not_recorded` |
| internal/codeindex/ondemand/signatures_test.go | ExtractContainerStub (4 tests) | split, see below |
| internal/lexkit/lexkit_test.go | Scanner primitives, ScopeStack, ident tables (17 tests) | rust/crates/parsers/src/gotests_lexkit.rs, 17 tests, see below |

## signatures_test.go

ExtractContainerStub is called by no Go command and has no Rust
counterpart. Its field fallback (extractGoFields) and the Python header are
shared with ExtractSignatureFromSource (`focus <file>`), so those
assertions are ported onto `signature::from_source` with the same inputs:

| Go test | Rust |
|---|---|
| TestExtractContainerStub_GoStruct | rust/crates/rnav/src/gotests_signatures.rs `container_stub_go_struct_fields` (contains-checks plus the exact goSignature line) |
| TestExtractContainerStub_GoInterface | `container_stub_go_interface_methods` |
| TestExtractContainerStub_NonGoUnchanged | `container_stub_non_go_unchanged` |
| TestExtractContainerStub_GoStructWithChildren | dropped: only asserts the stub with a child symbol is non-empty, a stub-only path (child signatures) Rust does not have |

## lexkit_test.go

| Go test | Rust (`gotests_lexkit::`) |
|---|---|
| TestScanner_PeekAndAdvance | `scanner_peek_and_advance` |
| TestScanner_LineCounting | `scanner_line_counting` |
| TestScanner_StartsWith | `scanner_starts_with` |
| TestScanner_SkipLineComment | `scanner_skip_line_comment` |
| TestScanner_SkipBlockComment | `scanner_skip_block_comment` |
| TestScanner_ScanSimpleString | `scanner_scan_simple_string` (the 4 subtests as table rows) |
| TestScanner_ScanInterpolatedString | `scanner_scan_interpolated_string`: on the Ruby parser's `rb_scan_interp_string` (`"…#{…}…"`; now `pub(crate)`), since Rust's lexkit has no shared ScanInterpolatedString. The callback-count check has no equivalent (fixed callback); stopping right after the closing quote is checked, plus a quote inside the interpolation |
| TestScanner_ScanInterpolatedString_Nested | `scanner_scan_interpolated_string_nested` (same scanner, nested `"a #{"b #{c}"}"end`) |
| TestScanner_ScanSlashRegex | `scanner_scan_slash_regex` |
| TestScanner_ScanIdent | `scanner_scan_ident` (ScanIdent = `scan_ident_table` with the default tables; zero-copy by pointer equality) |
| TestScanner_ScanIdent_EmptyOnNonIdent | `scanner_scan_ident_empty_on_non_ident` (empty slice for Go's nil) |
| TestScanner_SkipBalanced | `scanner_skip_balanced` |
| TestScanner_SkipAngles | `scanner_skip_angles` |
| TestScopeStack | `scope_stack` (Go's `Any` is `entries.iter().any` in Rust) |
| TestScopeStack_EmptyPop | `scope_stack_empty_pop` |
| TestIdentPredicates | `ident_predicates` (IsDefaultIdentCont = `DEFAULT_IDENT_CONT`) |
| TestScanner_SkipWSAndCSlashComments | `scanner_skip_ws_and_cslash_comments` (the 10 subtests as table rows) |

No Rust/Go behaviour difference was found; nothing is `#[ignore]`d.
