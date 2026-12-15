# rnav batch JSON protocol

The [Python SDK](../python/README.md) uses this versioned interface. Run
`rnav batch --json` at the Git root with one UTF-8 JSON object on stdin.
The command reads through EOF and returns one JSON object on stdout.

```json
{"schema":1,"request":{"action":"refs","name":"connect","include_noncode":true}}
```

Success returns `{"schema":1,"result":{...}}`. Failure returns
`{"schema":1,"error":{"kind":"stale","message":"..."}}` or kind `invalid`.
Reject unknown schemas. Requests reject unknown fields. Consumers should
ignore additional response fields.

## Queries

| Action | Request fields | Result |
|---|---|---|
| `files` | `pattern` is a slash path glob | `files` contains sorted relative paths |
| `refs` | `name`, optional `include_noncode` and `syntax` (both default false) | `references` contains classified occurrences. With `syntax`, each row also contains the [syntax fields](json.md#occurrence-syntax) directly. Comments and strings have kind `noncode`. |
| `symbols` | Optional exact `path`, `name`, `kind` | `symbols` contains declarations and their source spans |

References and symbols contain `path`, `hash`, `name`, `language`, `start`,
`end` and `line`. Byte offsets are zero-based, end exclusive, in the original
file including CRLF. Lines and byte columns are one-based. Symbols also have
`kind` and inclusive `end_line`. References add `col`, `role`, `classification`
(code, comment or string), `text` (trimmed line) and `is_test`.

The hash is the first 16 lowercase hex digits of SHA-256 of the original file
bytes. Pass it back unchanged. It guards a snapshot against accidental changes
and does not authenticate requests. References are lexical. A query provides
per-file snapshots and makes no repository-wide consistency guarantee.

The optional `refs.filter` object accepts `receiver`, `package`, `import_path`
and boolean `aliases`. Import filters add `import_path` and `confidence` to
each row. `symbols` accepts `package` directly. Package directories are
repository-relative. See [filter semantics](../README.md#filter-calls-and-edit-arguments).

## Editing

An argument change uses the call identifier's original byte offset, for example
`{"op":"argument","name":"Fetch","start":42,"index":1,"action":"replace","new":"30"}`.
Use `insert` to insert before an index, or `drop` with no `new` value to remove it.

Use `action: "plan"` for a preview or `action: "commit"` to apply. Submit the
same `files` array to each action. Only commit takes optional `verify` (default
false). The following example edits a file that originally contains exactly
`hello\n` and creates a second file.

```json
{
  "schema": 1,
  "request": {
    "action": "plan",
    "files": [
      {"op":"edit","path":"a.txt","hash":"5891b5b522d5df08","changes":[
        {"op":"span","start":0,"end":5,"old":"hello","new":"hi"}
      ]},
      {"op":"create","path":"b.txt","content":"new\n"}
    ]
  }
}
```

Each path appears once. Group all changes for an existing file under one
`edit`. All offsets and matches use original bytes. The available changes are

- `span` requires `start`, `end`, `old` and `new`. The old text must match
  the entire nonempty span. Copy start, end and name from a reference.
- `literal` requires `old` and `new`. Exactly one match is required unless
  `all: true` selects every nonoverlapping occurrence.
- `drop` requires `name`, `start` and `end` from a symbol. Rust checks the
  parser span before deleting whole lines and closing the gap.

Use slash-separated paths within the repository. Symlinks, special files,
parent traversal and Git metadata paths are unsupported. Edits require UTF-8
source. Creates require absent paths and hard-link support. Use trusted trees
and trusted verification hooks. External writers can race filesystem checks.

Results include `paths`, `count` (edit sites plus creates), `diff` (preview
only), `applied` and `verification` (null or an object with `code` and
`output`). Exit 0 means success. Exit 1 can mean an invalid or stale request,
write failure, or failed verification. Exit 3 means verification was requested
but no check was configured. Check `applied` before retries. Verification runs
once after publication and does not roll back changes.

The engine locks all targets and validates before publishing. Existing files
retain backups until every creation succeeds. On failure it attempts to remove
unchanged new files and restore the backups. Parent directories can remain.
A process crash can leave a partial multi-file edit. See [edit design](design/edits.md).
