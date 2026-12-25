# rnav help transform — inspect and multi-operation JSON transactions

`rnav inspect NAME ...` lists every occurrence of one or more names across the
repo (definitions with nearby source, calls, references, comments, and strings).

`rnav plan transform < edits.json` previews, and
`rnav commit transform [--verify] < edits.json` applies, a JSON array of edits
in one all-or-nothing transaction. Paths are repo-relative; all operations
address the original file bytes.

```json
[
  {"op":"literal","path":"src/api.rs","old":"fetch(key: &str)","new":"fetch(key: &str, limit: usize)"},
  {"op":"argument","name":"fetch","action":"insert","index":1,"new":"10","filter":{"in":"src/app"},"expect":4},
  {"op":"rename","name":"fetch","new":"lookup","filter":{"in":"src"},"expect":5}
]
```

Operations:
- `literal`: requires one unique match in `path` unless `"all": true`.
- `rename`: selects code sites for `name`; optional `"role"` (`def`, `call`,
  or `ref`), `"filter"` (`receiver`, `in`), and `"expect"` (exact match count).
- `argument`: selects call sites for `name`; `"action"` is `insert`, `replace`,
  or `drop` with zero-based `"index"`, optional `"filter"` and `"expect"`.

An unexpected count, missing match, or overlapping edit rejects the entire
transaction. Verification runs after writing and does not roll back on failure.
