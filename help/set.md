# rnav help set — JSON and YAML values by path

Use `set` instead of a load/modify/dump script. It splices only the value's
bytes, so indentation, key order, quoting and comments stay as they were.
`plan set` prints the diff.

```
rnav plan   set cf.json DistributionConfig.HttpVersion http2and3     # diff only
rnav commit set cf.json DistributionConfig.HttpVersion http2and3 --verify
rnav commit set deploy.yml on.push.branches '[master]'               # block list → flow
rnav commit set deploy.yml 'jobs.deploy.steps[Verify rollout].run' 'make verify'
rnav commit set cf.json 'Origins.Items[0].Id' api                    # [n] index
rnav commit set cf.json 'a."b.c".d' 1                                # or a["b.c"].d
rnav commit set deploy.yml env.NEW_KEY x                             # missing final key: inserted
rnav commit set cf.json a.b.c 1 --create                             # …and missing parent maps
rnav commit set deploy.yml env.OLD --delete                          # remove a key / item
rnav commit set deploy.yml jobs.x.needs --value @- <<'EOF'           # multi-line YAML block
- build
- test
EOF
```

- **Paths** are dotted keys, `[n]` indices, and quoted keys for names with dots
  or spaces. A bracketed name selects a list item by its `name:`/`id:` value,
  the same `steps[Verify rollout]` address `focus` prints. Always give the full
  path from the document root.
- **Values** are read as JSON/YAML literals: `http2and3` is a string, `true`,
  `42` and `null` keep their types, `[a, b]` and `{"k": 1}` are collections.
  `--string` forces a string. In JSON, text that is already valid JSON is
  written as typed; anything else is encoded. A YAML string replacing a quoted
  one keeps the old quotes.
- A new key goes after its last sibling, at the sibling's indent. A missing
  path segment exits 1, naming the deepest prefix that matched and the keys (or
  list bounds and item names) found there.
