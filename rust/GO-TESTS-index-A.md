# Go tests → Rust: index side, part A (ondemand parser tests)

Every test function is ported to a cargo test in `rust/crates/parsers/tests/go_*.rs` and checks the
parser's **raw** result (e.g. `ruby::parse_ruby` keeps Ruby's `module` type), not just the symdump
golden. Shared helpers: `rust/crates/parsers/tests/go_common/mod.rs`. No parser had a Rust test
before, so nothing was already covered. No test reads anything under `internal/`, `tools/`,
`experiments/` or a `*_test.go`.

| Go file | what it tests | where it went |
|---|---|---|
| internal/codeindex/ondemand/parse_ts_test.go | TS/TSX parser: fixture, overload spans, JSX desync, angles, regex vs division, probe linearity, JSX budget, destructuring, decorators… | `parsers/tests/go_parse_ts.rs` (17 tests, one per Go test; detail below) |
| internal/codeindex/ondemand/parse_groundtruth_test.go | Go/Python/Java/PHP/Rust parsers on verbatim real-world files | `parsers/tests/go_groundtruth.rs::ground_truth_{go,python,java,php,rust}`; inputs in `parsers/testdata/groundtruth/` (incl. `langs.go`, which TestGroundTruth_Go read from disk) |
| internal/codeindex/ondemand/parse_groundtruth2_test.go | Ruby/TS/C/C#/Kotlin/Swift parsers on real-world files | `parsers/tests/go_groundtruth.rs::ground_truth2_{ruby,type_script,c,csharp,kotlin,swift}` |
| internal/codeindex/ondemand/parse_groundtruth3_test.go | Lua/Zig parsers on real-world files (+ imports) | `parsers/tests/go_groundtruth.rs::ground_truth3_{lua,zig}` |
| internal/codeindex/ondemand/parse_python_test.go | Python parser: fixture, malformed def, PEP 695 type alias, trailing end lines | `parsers/tests/go_parse_python.rs::{parse_python_fixture, parse_python_malformed_def, parse_python_type_alias, parse_python_end_line_trailing}` |
| internal/codeindex/ondemand/parse_go_test.go | Go parser: fixture (receivers, imports with aliases), decl end lines | `parsers/tests/go_parse_go.rs::{parse_go_fixture, parse_go_decl_end_line}` |
| internal/codeindex/ondemand/parse_cpp_test.go | C/C++ parser: fixture, enum-constant parents, includes | `parsers/tests/go_parse_cpp.rs::parse_cpp_fixture` |
| internal/codeindex/ondemand/parse_bench_test.go | benchmarks of the hand-written parsers on external repos | dropped: Go benchmarks; replaced by `symdump -bench` (`rust/crates/parsers/bench.sh`) |

## parse_ts_test.go, per function

All in `rust/crates/parsers/tests/go_parse_ts.rs`. Case tables were converted mechanically from the
Go source (all 289 expected `type name Lstart-end` lines carried over); each table reports every
mismatching case before failing, as Go's `t.Errorf` loop does.

| Go test | Rust test |
|---|---|
| TestParseTS_Fixture | `parse_ts_fixture` |
| TestParseTS_OverloadSignaturesHaveValidSpan | `parse_ts_overload_signatures_have_valid_span` |
| TestParseTSX_JSXDoesNotDesync | `parse_tsx_jsx_does_not_desync` |
| TestParseTSX_NonJSXAngles | `parse_tsx_non_jsx_angles` |
| TestParseTS_AngleCastsNotJSX | `parse_ts_angle_casts_not_jsx` |
| TestParseTS_RegexDoesNotCrossNewline | `parse_ts_regex_does_not_cross_newline` |
| TestParseTS_RegexAfterFailedProbeOnLine | `parse_ts_regex_after_failed_probe_on_line` |
| TestParseTSX_ProbesStayLinear | `parse_tsx_probes_stay_linear`: the `strings.Repeat` inputs rebuilt with `str::repeat`; Go's 2 s per input in release builds, 10 s in debug builds. Runs on a 256 MiB thread (rnav's `PARSE_STACK`), since "template elements" nests `${` 30000 deep and the parsers recurse as Go's do on growable goroutine stacks |
| TestParseTSX_RegexAfterJSXBudget | `parse_tsx_regex_after_jsx_budget` (input built in code as in Go) |
| TestParseTS_FunctionExpressionNamedLikeVar | `parse_ts_function_expression_named_like_var` |
| TestParseTSX_ClosedGaps | `parse_tsx_closed_gaps` |
| TestParseTSX_BareAngleTypePositions | `parse_tsx_bare_angle_type_positions` |
| TestParseTS_SignaturesSkipStringsAndRegexes | `parse_ts_signatures_skip_strings_and_regexes` |
| TestParseTS_ModifierNamedMembers | `parse_ts_modifier_named_members` |
| TestParseTS_GeneratorStar | `parse_ts_generator_star` |
| TestParseTS_Destructuring | `parse_ts_destructuring` (the `strings.Repeat(" < y", 3000)` case rebuilt with `format!`) |
| TestParseTS_Decorators | `parse_ts_decorators` |
