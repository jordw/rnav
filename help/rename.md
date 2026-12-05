# rnav help rename — multi-site renames by vote

```
rnav plan rename Old --to New                 # the ballot: every textual occurrence, numbered
rnav plan rename Old --to New --in <scope>    # scope to a file or directory
rnav plan rename Old --to New --round tight|wide|widest   # locality rounds (default widest)
rnav plan rename Old --to New --expand <ids|all>          # full enclosing symbol for hunks
rnav plan rename old --to new --substring                 # inside larger tokens, all case forms

rnav commit rename Old --to New <mask> --verify           # apply the voted subset, then build
rnav commit rename Old --to New --code --verify           # one shot: every code site, no plan
```

**One shot.** When every code occurrence is the symbol you mean (a unique
name), `--code` renames them all in one call and leaves comments and strings
alone, with no `plan` step. It refuses, prints the ballot and applies nothing
when the name has more than one definition (a header and its source count as
one); then vote the ballot, or add `--force` if the definitions are one symbol
(an interface and its implementations). It also refuses when the comment/string
split itself is in doubt: a string occurrence on the same line as a code one, a
comment occurrence before a code one on its line, or one inside a string or
comment that never closes. A trailing comment (`x := f() // f again`) is fine. Vote that ballot
(`--force` doesn't skip this check).

Use `rename Old --to New`, not `Old->New` (the `>` is a shell redirect).

**The ballot.** Every word-bounded occurrence of the name, code first; comment
and string occurrences follow in a labelled tail. Classification ranks, it
never filters, so a real site the classifier mistagged (an unusual string
form it doesn't know) is still on the ballot to vote up. Each line brackets its occurrence —
`return «Foo»() + Foo()` — so two hits on one line are two distinct votes.

**The mask.** One character per candidate: `1` rename, `0` skip, `?` unsure
(skipped). It must cover every code candidate; the comment/string tail may be
left off (skipped). Commit refuses (exit 2, nothing applied) a mask with other
characters, one longer than the ballot, or one that stops inside the code
candidates. A blank mask accepts everything. Pass the same `--in`, `--round`
and `--substring` you planned with.

**Freshness.** `plan` records the ballot's fingerprint; a partial-vote commit
refuses if the tree moved since (a new occurrence, a shifted file). Re-run
`plan` and re-vote. A blank-mask commit needs no plan. `--force` skips the
check.

**Voting.** When a name belongs to several symbols (a method on multiple types,
an alias and its target), the ballot mixes them: accept the target's sites,
reject the rest. Always `--verify`: it catches a missed or wrong site, but a
consistent over-rename compiles too, so the vote is what picks the right
symbol.

**--substring** retires a concept across token forms and cases: `cart`→`basket`,
`Cart`→`Basket`, `CART`→`BASKET`, inside `cartItems`, `NewCartID`, `CART_TTL`.
Recall is raw substring, so reject coincidental matches on the ballot.

Commands cover the whole git repo from any subdirectory.
