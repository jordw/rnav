# Lexical call graph: how accurate?

The question: could a callees view, built only from rnav's symbol index and
no type resolution, show the function a call really reaches?

- `gotruth/` (separate module, needs `golang.org/x/tools`) type-checks Go
  packages and prints every call with its real target. This is the answer key.
- `score truth <repo> <truth.jsonl>` looks each callee name up in the index,
  ranks the definitions closest-first and grades them against the key, in three
  variants:
  - locality only
  - plus a package filter: `pkg.Foo` keeps only definitions in `pkg`'s import
    directory, or none for a package outside the repo
  - plus a declared receiver: definitions whose receiver is the type the
    qualifier was declared with nearby (`f *FileStore`, `x := &Foo{`) go first
- `score proxy <repo> [n]` has no key and works on any language. It counts
  how many definitions each call-shaped name in n sampled function bodies has.

```
cd ~/.cache/rnav-eval-corpus/kubernetes
gotruth ./pkg/kubelet/... ./pkg/controller/... ./pkg/scheduler/... ./pkg/proxy/... > truth.jsonl
# score lives in rnav's experiments module (experiments/go.mod):
(cd <rnav>/experiments && go run ./callgraph/score truth ~/.cache/rnav-eval-corpus/kubernetes "$OLDPWD/truth.jsonl")
```

## Results (2026-10-14)

Kubernetes, 42,152 calls (non-test code). The right definition was listed in
every case; the question is how high it ranks.

| calls | share | first, locality | first, + package filter | first, + receiver |
|---|---|---|---|---|
| functions | 29% | 96% | 98% (92% unique) | 99% (93% unique) |
| concrete methods | 35% | 39% | 39% | 50% (top 3: 65%) |
| interface methods | 18% | no single answer: 14% have 2–3 candidates, 64% have 11 or more | | |
| stdlib/external | 17% | 5% show no candidates | 54% show none | 55% show none |

Methods with 11 or more same-named definitions (64% of method calls, such as
`String`, `Marshal` and `DeepCopy` in generated code) rank first only 26% of
the time even with the receiver hint. Those receivers come from fields and
call chains (`pod.Spec.DeepCopy()`) that a nearby declaration doesn't name.

Definitions per call-shaped name, 300 sampled bodies per repo (`proxy`):

| repo | 0 | 1 | 2–3 | 4–10 | 11+ |
|---|---|---|---|---|---|
| kubernetes (Go) | 4% | 25% | 10% | 12% | 50% |
| linux (C) | 25% | 30% | 30% | 11% | 4% |
| spring-framework (Java) | 10% | 18% | 17% | 20% | 34% |
| vscode (TS) | 13% | 18% | 11% | 21% | 38% |
| pytorch (Python) | 32% | 16% | 11% | 11% | 30% |
| tokio (Rust) | 48% | 16% | 9% | 12% | 15% |
| rails (Ruby) | 34% | 20% | 24% | 8% | 14% |
| roslyn (C#) | 13% | 20% | 18% | 17% | 32% |
| kotlin | 17% | 21% | 12% | 12% | 38% |

Conclusions:

- Lexical callees are accurate for functions: one candidate, or the right one
  first, about 99% of the time in Go. C is similar, since it has no methods.
- Method calls on common names can't be resolved lexically. The honest output
  is "`String`: 3305 definitions", not a guess.
- The symbol index drops method receivers (`Receiver` is empty for every
  indexed method; a fresh parse has them). The receiver ranking needs that
  fixed.
