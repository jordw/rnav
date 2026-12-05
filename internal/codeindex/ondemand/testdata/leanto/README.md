# leanto cross-language corpus

One program, six languages: generated code vendored from
[leanto](https://github.com/jordw/leanto) at commit
`65fa9014c92887f6e3381c9870916b1e4ad7c4fc` (2026-12-05), MIT licensed (see
`LICENSE`, copied from that repository). leanto compiles a Lean program into
equivalent TypeScript, Ruby, Python, Java, Go and Rust; the same declarations
in every language make a parallel corpus for rnav's hand-written parsers.

Contents (files renamed to `<Module>.<ext>` so each module lines up across
directories):

- `lean/`: the Lean sources, `Examples/*.lean` and four `Fixtures/*.lean`.
- `go/ java/ py/ rb/ rs/ ts/`: leanto's committed output for them, from
  `tests/go/gen/{examples,fixtures}/<m>/<m>.go`, `tests/java/gen/{examples,fixtures}/*.java`,
  `tests/py/gen/{examples,fixtures}/*.py`, `tests/rb/gen/{examples,fixtures}/*.rb`,
  `tests/rs/gen/src/{examples,fixtures}/*.rs`, `tests/ts/gen/{Examples,Fixtures}/*.ts`
  (not the `.codec.ts` companions).
- Modules: the eight examples (Cart, FeatureFlags, Money, ORSet, Paxos, Raft,
  Semver, Validators) and the fixtures Classes (type classes, derived BEq),
  Collections (maps, sets, slices, sorts), NestedOption (nested `Option`s)
  and Visibility (`@[leanto private]`, Lean `private`, mangled names).
- `expected.json`: the expected API, derived from `lean/*.lean` by
  `gen_expected.py` (never from rnav's output). After changing the Lean
  files, regenerate it: `python3 -I gen_expected.py > expected.json`.

`../../leanto_test.go` checks it: `TestLeantoCrossLanguage` finds every
`@[leanto]` declaration in each language's outline under that language's
naming convention, kind and scope; `TestLeantoSpans` checks every symbol's
span. To refresh from a newer leanto, copy the same files again, regenerate
`expected.json`, and update the commit above.
