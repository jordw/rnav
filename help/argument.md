# rnav help argument — edit call arguments by index

```
rnav plan   argument NAME --index N (--replace TEXT | --insert TEXT | --drop) [--receiver ID] [--in SCOPE]
rnav commit argument NAME --index N (--replace TEXT | --insert TEXT | --drop) [--receiver ID] [--in SCOPE] [--verify]
```

Argument indexes start at zero. `--insert TEXT` inserts before index `N` or
appends when `N` equals the call's argument count. `--drop` removes argument
`N` and its separating comma.

Selections are lexical. Preview with `plan` before `commit`, or use the
shorthand `rnav NAME --set-arg|--insert-arg|--drop-arg` (`rnav help query`).
An out-of-range index, unbalanced call, or overlapping edit rejects the
transaction. Verification runs after writing and leaves edits in place on
failure.
