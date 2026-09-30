# rnav help drop — deletion sweeps by vote

```
rnav plan   drop --match '<text>' [--in <scope>]        # ballot the deletion candidates
rnav commit drop --match '<text>' <mask> --verify       # delete the voted subset, then build
rnav commit drop --in <file>:<lo>-<hi> --verify         # delete known lines, no vote
```

For sweeping something out of the codebase — debug prints, a deprecated call,
dead code. Each occurrence's line is a hunk; a line that leaves brackets open
extends to the end of its statement or block (the ballot shows `… (+N lines)`),
and overlapping regions merge. Comment/string occurrences rank into the
tail, as in a rename.

The match is literal (like `replace --old`, not word-bounded). The mask and
freshness rules are the rename ones (`rnav help rename`): a partial-vote commit
refuses if the tree moved since `plan`, and a blank mask deletes every match —
vote unless you mean that. No matches is exit 1. Always `--verify`: a deletion
can orphan a caller the ballot never showed.
