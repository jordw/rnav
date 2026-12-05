# rnav design history (pre-1.0)

> **Historical.** This is the design spec rnav was built from, kept verbatim
> as the record of its bets and their reasoning. It is not a description of
> rnav as shipped: the surface, syntax and phase plans below predate 1.0 and
> differ from it in places (its own status note, next, lists the main drifts).
> For rnav as it is, read [DESIGN.md](../DESIGN.md), [STABILITY.md](../STABILITY.md)
> and `rnav help`.
>
> Code comments cite this document's sections as `§N` (for example
> `docs/history.md §6.3`).


> **Implementation status (2026) — read before the spec below.** rnav is **built and
> dogfooded**, not a pending spec. Both halves shipped: the read core (`orient`/`focus`/
> `files`/`refs`) and the **edit half** (`plan`/`commit` with `rename`/`replace`/`drop`/
> `create`). The phase/gate framing further down (§10.2 "not yet greenlit", §12 gates, §13
> phases) is **historical** — it records the pre-build plan, not current state; the read and
> edit halves it gates are both live. Specific drift to be aware of while reading:
>
> - **The surface differs from §5.** The shipped CLI is `orient`, `focus`, `files`, `refs`,
>   `changed`, `plan`, `commit`, plus the meta commands `install` (writes the agent
>   cheatsheet into `~/.claude/CLAUDE.md`), `verify` and `version`. §5's `index`/`status`
>   were never shipped: the index is built on demand.
> - **Rename syntax is `rename Old --to New`**, *not* the `Old->New` shown in §5 (the `>` is
>   shell redirection). Shipped rename flags not described below: `--substring` (match inside
>   larger identifiers, case-aware), `--expand` (full enclosing symbol for `?` hunks),
>   `--round tight|wide|widest`, `--force` (skip the stale-plan freshness check). Every ballot
>   now includes comment/string occurrences as a class-tagged tail (classification ranks, not
>   filters — §4A.2), so the former `--include-text` flag is retired (still accepted as a no-op).
> - **The tight round gates on locality, not the import-gate** (§6.1/§6.2's import-gate prose
>   is superseded — see §12.2; the import-resolution code was deleted).
> - **Not built / deferred:** the Python API (§5.1), the `emit` verb (§5), multi-file
>   journaling (§11.3). `anchor` shipped folded into `orient --address`, never as its own verb.
>
> Everything below is preserved as the **design rationale** — the bets and their reasoning,
> which remain accurate — with the state caveats above applied.
>
> Status: **implementation spec — v2 (loop-centric revision)**. Successor to `edr`; repo
> stood up at `github.com/jordw/rnav`. Hardened by adversarial review against the edr
> codebase and by a measurement session (the §12 harness lives in `experiments/vote/`).
>
> **Read this first.** The organizing principle is the **one loop** — *enumerate → render →
> vote → act* — specified in **§4A**, which supersedes the read/edit/meta framing. The
> command surface (§5) is now **8 verbs** organized by loop role, and the **vote is the
> load-bearing primitive** (a general triage channel), not a rename subroutine. The detailed
> mechanics below remain valid as written: data model (§5.2), vote wire format (§6.3), handle
> resolution (§7), carry-over manifest (§9.1), gate protocols (§12).
>
> **v2 amendments (what changed since v1):** (1) §4A core loop is authoritative; (2) §5
> surface = 8 verbs — `anchor` folds into `orient --address`, `emit` is deferred; (3)
> precision comes from **token classification**, not locality — locality is an *ordering*
> signal only (§4A.2, §6.2); (4) the vote has two modes, **tool-internal** (edit selection)
> and **surfaced** (retrieval/triage), §4A.1; (5) §10.1–10.2 record measured findings —
> widest-round recall = 100% on Go/TS/Ruby, and lexical *beats* scope on TS barrels.
>
> Settled since the v1 draft: no CLI staging buffer (§5/§5.1); handles are
> shortest-legible-disambiguator with a `file:symbol` fallback (§7); `commit --verify` exists
> (§5); the import graph is a universal **lexical import-gate** with no per-language resolvers
> and no `scope` coupling (§6.1, §12.2), so `scope/` is deleted 100%. The remaining unknowns
> are the **empirical gates** in §12 — vote accuracy at scale (12.0) and the surfaced-triage
> bet — not design forks. Phase-0 gate status is tracked in §10.2.

## 1. What rnav is

rnav is an **agent-first code tool** whose job is to get an agent to the exact right
code as cheaply as possible, and to make its edits safe — without doing the agent's
thinking for it.

The thesis inverts edr's:

- **edr's bet:** make the *tool* smart (scope graph, semantic rename) so the agent can stay dumb.
- **rnav's bet:** the *agent* is the semantic engine. The tool supplies cheap retrieval,
  addressing, labeling, and budgeting over a context too big to hold — then gets out of the
  way and lets the agent read and decide.

Two lines shape everything:

1. **Finishable only.** rnav keeps code it can finish and guarantee (lexers + light
   structural extraction) and deletes the *scope/binding graph* — the part that approximates
   semantics forever. The agent reconstructs binding semantics by reading, for free.
   (Note: this is "delete the binding graph," not "downgrade to 20-line lexers" — see §5/§9.)
2. **The tool's edit story is a pure `repo -> plan` compiler.** Deciding *what* to change is
   a pure, golden-testable function; applying is a dumb, hash-guarded splice. Mutation is
   per-file atomic with backup-based recovery (true multi-file atomicity is an open
   question — §6, §11).

## 2. Name

**rnav** — read/navigation; the tool's center of gravity is navigation and addressing.
(Rejected: `edr` — its `ed-` foregrounds the part we shrink. `gps`/`nav` fit the metaphor
but lose the lineage.)

## 3. Design principles

- **Agent supplies comprehension.** The tool labels and addresses; it does not resolve
  binding semantics. The agent reads and knows.
- **Finishability is the axis — applied to the *binding graph*, not all per-language code.**
  rnav still has per-language lexers and light structural extraction (these already exist in
  `lexkit`/the parsers). What it deletes is `scope/`: cross-file binding, namespace
  resolution, hierarchy walking, declaration merging.
- **Output/turn economy is the optimization target.** Minimize the agent's *generated*
  tokens and round-trips: handles not paths, anticipatory results, plans not data. Rename is
  the worked case: the agent votes one token per candidate hunk (§6.1), so noisy refs cost
  ~1 token each to reject rather than inverting the economy — the only real cost is the
  expand-on-`?` tail.
- **Purity where possible.** Read queries and the edit planner are pure functions of the
  repo: testable, cacheable, golden-guaranteeable.
- **The index is derived data.** Files are the only source of truth. This makes *full
  recompute* always safe; it does **not** make *incremental patch* free (§6, §11.2).

## 4. Architecture (component stack)

Bottom-up. [F]inishable per-language, [U]niversal, [N]ew, [K]ept-from-edr.

```
CLI + command registry            [K] slimmed: no write category
Python API (agent-scripting)      [K] thin in-process binding over the SAME dispatch core
Output / transport                [K] budgeted JSON+body, diff rendering, anticipatory fields
Edit planner  (diff compiler)     [N][U] pure: (repo + intent) -> plan(hunks: offset, pre-hash, bytes)
Plan value + commit               [N] Plan is a value (no buffer); validate-all-then-write-all, per-file atomic (+ recovery)
Query / retrieval                 [K] orient, focus, files, refs(heuristic + capped filter), handles
Index  (derived substrate)        [K] trigram, symbol/identifier index, walk (import graph -> on-demand lexical gate, §6.1)
Structural engine                 [N][U] brace/indent chunking, name/kind/container + import-span + alias-edge extraction
Lexers                            [F] tokenize per language + config (already ~22 langs in lexkit)
```

Per-language surface = lexers + light structural extraction + a small set of lexical
extractors (imports, alias edges). What's deleted is the binding/scope layer *above* this,
and — new since the draft — the per-language **import resolvers** (replaced by a universal
lexical import-gate, §6.1).

### 4.1 Per-language surface (concrete)

What actually carries a per-language implementation, and what is universal:

**Universal — `internal/lexkit` (no language facts).** `scanner` (byte cursor, comment/space
skipping), `idents`, `strings`, `balanced` (delimiter matching), `scope` (a generic
`ScopeStack[T]` *data structure*, not binding logic). Every parser is built on these.

**Per-language — KEPT:**
- **Structural parsers `parse_<lang>.go`** (14: go, cpp, csharp, java, kotlin, lua, php,
  python, ruby, rust, scala, swift, ts, zig; ~22 extensions via `langByExt`). Hand-written
  tokenizer + structural extractor -> `[]SymbolInfo` (`Type`, `Name`, byte/line range,
  `Body`, `ParentIndex` for container nesting, `Receiver`). Each also extracts **import-
  statement spans**. This is the engine under `orient`/`focus`/`anchor`, signatures, the
  import-gate, and the alias-edge extractor.
- **File-scoped outliners `parse_yaml.go`, `parse_erb.go`** — indentation / `<% %>`-tag
  scanners with no imports and no scope. Names are synthesized paths (`jobs.deploy.steps
  [Verify rollout]`, `content_for:sidebar`), so `langConfig.fileScoped` keeps them out of
  repo-wide walks and the symbol index; `focus file:<path>` resolves them (exact, else a
  unique trailing path) via the live per-file parse.
- **Tiny config `langConfig`/`langByExt`** — five facts per language: `id`, container style
  (brace / indent / keyword), `containerClose` (`"end"` for Ruby), `methodsOutside` (Go),
  `fileScoped` (YAML, ERB).
- **Signature rendering `signatures.go`** — per-*family*: `goSignature`, `pythonSignature`,
  `braceSignature` (C-likes), field extractors, `containerHeader`, docstring extraction.

**Per-language — NEW (lexical, small):**
- **Alias-edge extractor** — per-language renaming-alias / re-export syntax
  (`export { X as Y }`, `from m import X as Y`, `using Y = X`, `alias_method`) -> `X -> Y`
  edges that feed the rename widening rounds (§6.2). Detection only, no resolution. This is
  the answer to residual (a); it lives at the parser layer beside import extraction.

**Universal — derived from parser output (NOT per-language):**
- **Lexical import-gate** — trigram-match the rename target's path/module components against
  the import-statement spans the parsers extract. Computed on demand, permissive, no
  resolution. Replaces edr's 15 per-language import resolvers (§6.1, §12.2).

**Per-language — DELETED:**
- `internal/scope/<lang>/` builders (14), `builtins/`, `namespace/` (cross-file scope),
  `reconcile.go` (declaration merging) — the binding graph (~30k LOC).
- `imports_<lang>.go` (15) — replaced by the universal lexical import-gate above.

## 4A. The core loop — v2 revision (authoritative shape)

rnav's whole job collapses to one loop: **enumerate → render → vote → act**. This is the
organizing principle; the command surface (§5) is sugar over it. Every operation — rename,
search, dead-code cleanup, a single-region edit — is an instance, differing only in two
pluggable boxes (the *enumerator* and the *act*). The middle — render, vote, expand — is one
mechanism, written once, shared by everything.

```
   query ─────────▶ ENUMERATE     lexical · total recall · no scope
  (a predicate)         │  Candidate[] {file, line, span, class}
                        ▼
                     RENDER        classify-filter · budget · order
                        │  ballot:  [id] loc kind / ctx
                        ▼
   YOU ───────────▶ VOTE           read ballot, emit "110?01"
                   │ "?" ↺ expand │ accepted id set
                        ▼
                     ACT           focus · splice · drop · run
                        │  result + new repo state
                        ▼
                 (loop again, or done)
```

**The typed edges are the contract:**

| edge | carries | producer |
|---|---|---|
| `query → ENUMERATE` | a predicate: *content* \| *name/kind* \| *refs-to* \| *ref-count* \| *one region* | agent (cheap) |
| `ENUMERATE → RENDER` | `Candidate[]` — total-recall, every textual hit, classification-tagged | tool |
| `RENDER → VOTE` | a ballot in §6.3 wire format — filtered by *class*, budgeted, ordered | tool |
| `VOTE → ACT` | a bit-vector → accepted-id set — **the only thing the agent emits**, ~1 tok/item | agent (cheap) |
| `ACT → repo` | a typed action over the accepted set, hash-guarded splice (§5.2) | tool |

**Same shape, different tasks — only ENUMERATE and ACT change:**

| task | ENUMERATE (predicate) | ACT | render+vote+expand |
|---|---|---|---|
| rename | token occurrences | splice new name | identical |
| search | content match | focus | identical |
| dead-code | ref-count == 0 | drop | identical |
| add-param | callsites of `f(` | splice arg | identical |

**The agent touches exactly one edge — the VOTE edge.** It reads a rendered ballot and emits
a bit-vector; enumerate, render, classify, splice are all tool. That is "the tool gets out of
the way" (§1) made literal: the agent's entire surface area against rnav is a positional
bitstring over a list. The cost and the safety both concentrate off the happy path: the `?` →
expand branch (where real judgment is spent) and the splice (which must be hash-guarded).

### 4A.1 The vote has two modes

The v1 draft kept the vote tool-internal (§6.3). It is actually a general **cheap
agent-judged subset-selection** primitive with two modes:

- **tool-internal** — the agent wants the *result*, not to orchestrate the rounds. Right for
  edit-selection (rename: `plan` runs the rounds internally, the agent votes, `commit`
  applies). This is the §6.2/§6.3 path.
- **surfaced** — the agent's triage *is* the operation. Right for retrieval: `files`/`refs`
  return a ballot, the agent votes, the accepted set is focused/acted on. This generalizes the
  vote to search-result triage, dead-code, and lint-finding triage — arguably more of agent
  work than editing is.

The vote fits *selection over an enumerable set with roughly-independent per-item judgment*.
It does **not** fit authoring (write new bytes), open-ended reasoning (no candidate list), or
joint-constraint selection (1 bit cannot express coupling between items). The vote is an
*available* return mode, never mandatory — forcing a 1-bit channel onto a nuanced task is a
failure mode. The surfaced mode is a **bet, not yet measured** (§10.1); build it so it can be
tested cheaply, do not assume it.

### 4A.2 Layering rule: recall in the base, precision from classification, locality for ordering only

The measurement session (§10.1) produced one load-bearing rule for the candidate stack:

- **Recall lives in the total-recall lexical base.** Every textual occurrence is enumerated;
  nothing is filtered out of the base. Measured: widest-round recall = 100% on Go/TS/Ruby.
- **Classification *ranks*, it does not *filter*.** The classifier is a fallible generic pass
  (three comment/string styles, extension-keyed — imperfect on Rust lifetimes, raw strings,
  docstrings, prose files). If it *removed* candidates, its errors would be silent recall
  loss: a real code site misread as a string (a Rust `&'a Thing`) would vanish from the
  ballot, and the rename would silently miss it — the one failure `--verify` can't always
  catch. So classification only **orders** candidates (code first; comment/string to a tail
  that a short vote mask auto-rejects) and **labels** them. A misclassification can then only
  mis-rank or mis-label an occurrence, never drop it — the vote, not the lexer, decides which
  sites are real. This keeps the classifier off the correctness path (the same
  fail-safe principle as the vote and the plan cache: a fallible judgment yields a rejectable
  candidate, not a silent deletion) and, as a bonus, folds the old code-only-plus-detect-and-
  warn-on-strings behavior into one ballot: string occurrences are votable tail hunks, so a
  dynamic-dispatch site (reflection, string-keyed lookup) is swept by voting it up rather than
  merely warned about.
- **Locality (same-dir / import-gate) is an *ordering and cost* signal only — never
  load-bearing for recall.** Measured: dir-scoping tanks recall on exported symbols
  (`Rel` → 0.03). The moment locality decides *membership*, recall collapses.

So: never buy precision (or ergonomics) with anything that can drop a true site. Classification
and locality both only *order* the ballot so the cheap-and-precise prefix usually suffices
(§6.2); the widest base stays the recall backstop.

## 5. Command surface

The surface is **8 verbs, organized by loop role (§4A)** (the shipped CLI adds a 9th,
`install` — see the status note at the top). Everything is one-shot and stateless: a `Plan`
is a value the agent holds and hands back to `commit` — **no server-side staging buffer**
(§5.2).

**Enumerators** (query → candidates; any can render a ballot — §4A.1):

| Command | Predicate | Args / flags | Returns |
|---|---|---|---|
| `orient [path]` | symbol name / kind / structure; also resolves a symbol's address (the former `anchor`) | `--grep <re>`, `--body <str>`, `--glob`, `--lang`, `--kind`, `--address`, `--budget <n>` | overview / symbol list / handle |
| `files <pattern>` | content fulltext, or path-glob (auto when pattern has `**`/`*/`) | `--budget <n>` | matches |
| `refs <target>` | refs-to — the canonical vote enumerator | `--round tight\|wide\|widest` (default auto-widen, §6.2); `--ballot`; `--budget <n>` | candidate hunks / ballot (§6.3) |

**Acts** (selection → effect):

| Command | Act | Args / flags | Effect |
|---|---|---|---|
| `focus <target>` | read the selection (the dominant act) | `target = handle \| file \| file:symbol \| file:a-b`; `--sig`, `--skeleton`, `--budget <n>` | region + anticipatory context |
| `plan <intent>` | edit, dry-run half: produce the ballot + Plan, pure | `--in <target>` (file/dir, or `file:lo-hi` line range for `replace`/`drop`); intent = `rename` / `replace` (literal or range) / `drop` (range delete) / `create` | compiles `(repo,intent) -> Plan` (§5.2); **mutates nothing**; prints diff + plan `handle`. (`move` is not implemented — a symbol move is `drop` + `create`.) |
| `commit <handle> [accept_mask]` | edit, apply half: mask → hash-guarded splice | `--verify` (build/typecheck), `--dry-run` | re-derive Plan, check `repo_guard`, **validate-all then write-all**, reparse touched files |

**Meta:** `index` (full or touched-file reparse), `status` (index freshness + external-change
detection).

`rename` is `plan rename Old --to New` driven by the tool-internal vote (§4A.1, §6.1/§6.3): `plan`
emits ordered candidate hunks, the agent returns a vote bit-vector, `commit <handle> <mask>`
applies the accepted set. `accept_mask` defaults to all-accept for non-rename mechanical
edits. Prefer `commit --verify` for any rename — the cheapest real correctness signal
(well-formed != compiles); read-back alone does not catch type errors.

**Folded / deferred (v2, §4A):** `anchor` → an `orient --address` mode (addressing is a
*property of every candidate*, not a stage in the loop). `emit` (Plan → unified-diff artifact
for `git apply` interop) → **deferred**: it touches no loop edge and is "never an apply path";
revive only if interop demand appears.

### 5.1 Python API (agent-scripting)

A thin in-process binding over the **same dispatch core** the CLI calls — never a parallel
implementation (the one hard rule; two code paths would drift past the golden tests).
Motivated more than edr's: rnav's intents/hunks/multi-line diffs make shell escaping worse,
and a script does N operations in *one* turn — the §3 turn-economy target.

**But the acceptance vote (§6.1) blunts this.** The dominant edit op is now the per-hunk
vote, and a vote is the *LLM* reading rendered hunks and emitting bits — it cannot happen
inside a deterministic script (a Python predicate over `receiver_type` is just the filter
re-implemented, not the agent's read-judgment). So the interactive rename loop is CLI/tool-
native regardless. What the Python API still uniquely buys is **fully-deterministic bulk** —
sequences where the decision *is* a code predicate and no per-hunk judgment is needed (the
`drop every zero-ref symbol` example below). A real but narrow niche; whether it earns a
whole second surface is gated (§12.7).

```python
import rnav
for s in rnav.orient("internal/", grep="^helper", kind="function"):
    if not rnav.refs(s):                      # pure reads
        plan = rnav.plan(f"drop {s.name}")    # pure: returns a Plan, mutates nothing
        plan.commit()                         # validate-all-then-write-all splice
```

**The staging buffer is an object here, not session state.** `plan = rnav.plan(intent)`
returns a live `Plan`; `plan.stage/modify/drop/show/commit` refine it in memory with zero
persistence cost. So the division of labor is: the **CLI stays one-shot** (`plan -> commit`,
no buffer file); the **Python API owns stateful composition**. This is the natural home for
*deterministic* compose-heavy scripting (no per-hunk vote), and partly answers §12.4 — but
see §12.7 on whether the interactive path needs it at all.

Agent-scripting only — consistent with the agent-only non-goals (§14), not a public SDK for
human/CI pipelines.

### 5.2 Data model (Plan / Hunk)

The planner is a pure function `(repo, intent) -> Plan`. A `Plan` is a **value**, not
server-side state: the agent receives it (and its `handle`) and hands the handle back to
`commit`. Nothing persists between commands.

```
Hunk {
  file      string   // repo-relative path
  offset    int      // byte offset of the splice point
  len       int      // bytes replaced (0 == pure insert)
  pre_hash  uint64   // hash of current bytes at [offset, offset+len)
  bytes     []byte   // replacement bytes
  ctx       string   // rendered surrounding context for the vote (§6.3)
  id        int      // positional index within the Plan == vote address
}

Plan {
  intent      string   // the mechanical edit, verbatim (re-derivable)
  fingerprint string   // digest over the ORDERED hunk sequence (file, offset, len, repl), at plan time
  handle      string   // shortest-unique prefix of hash(intent) (§7)
  hunks       []Hunk   // ordered; id == index
}
```

`commit(intent, accept_mask)`:
1. re-derive the Plan from the intent (pure planner over the **current** repo);
2. **stale-plan guard** (only for a partial `accept_mask` — a positional vote): look up
   the fingerprint `plan` recorded for this intent in the per-repo plan cache
   (`internal/plancache`). No fresh entry, or a fingerprint that doesn't match the
   re-derived plan → the tree moved (or was never planned): **fail loud, apply nothing**,
   re-plan. The fingerprint is over the *ordered hunk sequence*, not just the touched-file
   hashes, because the mask is positional: mask bit `i` must still address the occurrence
   the agent voted on, so a newly-added occurrence *file* (which changes no existing file
   but reorders/extends the ballot) has to trip the guard too;
3. **validate-all** every accepted hunk's `pre_hash` across all files, **then write-all** via
   the `internal/edit` Transaction splice.

**Safe by default, no flag to carry.** The guard is a tool-enforced invariant, not an opt-in
parameter: `plan` writes the ballot fingerprint to the cache, `commit` consults it
automatically, and a successful commit consumes the entry (a TTL sweep collects plans that
were never committed). So the guarantee holds even for an agent that constructs the commit
from memory. Design choices that keep this honest:
- **An all-accept commit (blank mask) needs no plan on record** — renaming every site is
  order-independent, so drift can't misalign it. Only a *selective* vote is guarded.
- **A cache miss fails safe, not open:** a partial vote with no matching plan is refused, and
  the remedy — re-run `plan` — is a pure, sub-second function that re-records the fingerprint.
  An over-eager eviction costs one extra `plan`, never a wrong edit. The cache is thus a
  convenience layer over correctness, never a correctness *dependency*.
- **`--force`** is the sole escape hatch — a deliberate "apply this partial vote without a
  freshness check" (also what tests use). There is intentionally **no** `--expect`-style
  flag to hand-carry the fingerprint: a guard you can forget to pass is the weak kind, and
  every case it would serve (cold cache, cross-machine) is one where re-planning is the
  simpler, safer answer.
- **Concurrency:** the entry is keyed by intent (so `commit` finds it without the agent
  carrying an id), so two agents planning the *same* rename over *different* tree states in
  one worktree get last-write-wins — which fails safe (the loser's commit sees a mismatching
  fingerprint and refuses). Concurrent selective renames of one symbol in a single checkout
  are pathological; the outcome is a spurious refusal, not corruption.

Step 3's `pre_hash` guard is a separate, microsecond-wide within-commit TOCTOU check
(re-derive → write); step 2's cache guard is what spans the plan→commit *process* boundary —
the two are complementary, not redundant.

This is check-then-write like `git apply`, hermetic, per-file atomic with backup recovery —
**not** multi-file crash-atomic (§11.3). `accept_mask` is the vote (§6.3), one bit per hunk
`id`; absent mask == all-accept.

## 6. The edit model

Editing decomposes into a **pure planner**, a **dumb applier**, and a **reconcile** — each
finishable. The planner stages hunks into a buffer; the agent refines at hunk granularity;
commit applies them.

**Atomicity — corrected.** The applier is rnav's own pure-Go hash-guarded splice
(`internal/edit/transaction.go`), the *only* path that mutates files — **per-file atomic
with backup-based recovery, NOT crash-atomic across files** (its own docstring says so). To
recover git apply's one real virtue (reject the whole patch if any part is stale), commit
runs a **validate-all-then-write-all** pass: re-check every hunk's pre-hash across all files
*before* writing any. That gives whole-plan reject-on-mismatch hermetically — git apply is
check-then-write too, so this matches it — but it is **not** crash-atomic: a kill mid-write
still leaves some files mutated and `.backup` files stranded for recovery. True
all-or-nothing multi-file commit requires a journal/WAL — deferred, see §11.3.

**Index update — corrected.** rnav authored the plan, so on commit it knows exactly which
files changed and **re-tokenizes just those files** to refresh the index. This is *bounded
reparse of a handful of files*, not a zero-reparse delta (trigram postings are file-ID
lists; a byte-splice shifts offsets non-locally; there is no posting-delta API). Still far
cheaper and more consistent than edr's eventual-consistency staleness, but it is a reparse,
and **cross-file derived data (import graph, ref counts) for the touched files is
invalidated and recomputed**, not patched in place.

**Output vs apply — the `emit`/`commit` split, corrected.** rnav has exactly one mutation
mechanism: its own splice (above). `emit` is **not** a second apply path — it renders the
plan as a unified-diff *artifact* for review, interop, or the agent's own eyeballing (it is
`show` to a file). What it is **not** is "pipe to `git apply`": git apply runs the repo's
`.gitattributes` clean/smudge filters and honors `core.autocrlf`/renormalization, so the
bytes it writes can differ from the planned bytes — silently **breaking the golden-diff
guarantee** (§8), since the planner is golden-tested but git apply is never invoked in those
tests. It also has no fuzz (one stale context line rejects everything) and drifts across git
versions. So git apply would be the single non-hermetic, non-finishable, externally-
versioned component in the stack — exactly what "finishable only" says to delete. A user
*may* take the emitted diff to `git apply` themselves; that is explicitly outside rnav's
correctness boundary.

**Phasing follows.** Phase 3 ships the pure planner + the hermetic splice, refreshing the
index by reusing the existing external-change reparse; Phase 4 adds precise in-process
re-index, the staging-buffer state machine, and multi-file journaling (only if 12.0 shows
it's needed).

**The filter (replaces scope for `refs`).** A pipeline of cheap discriminators over
name-matches, capped at language-agnostic layers:
1. lexical context (drop comment/string matches) — lexer
2. is-a-definition (drop other same-name decls) — symbol index
3. lexical import-gate (drop files whose import-statement text doesn't mention the target's
   module/path tokens) — trigram over extracted import spans; no resolver, no scope
Plus a **kind-guard** (exclude namespaces/macros/leaf-constants from rename targeting).

### 6.1 The rename acceptance vector — what the filter feeds

Rename does not ask the filter to be *correct*; it asks it to be *complete*. rnav gathers
every candidate hunk (name-match survivors of the filter, each carrying enough surrounding
context to be judged) and the agent returns a **per-hunk vote: `1` accept / `0` reject /
`?` unsure**. This is a constrained bit-vector — ~one *output* token per hunk, generated
fast; the hunks themselves are *input* (prefill, cheap, cacheable). The agent is a binary
relevance classifier over candidate spans, not a prose reasoner — the task LLMs are fastest
and most reliable at.

Three consequences reshape the filter's job:

- **Optimize for recall, not precision.** A false positive is one `0` token — cheap and
  recoverable. A false negative is *unrecoverable*: a true site the filter drops is never
  shown, so the agent cannot vote it back. So the filter should be **permissive** — ship the
  noise, let free `0`s clean up. (This reframes §10's scary noise numbers: post-filter
  precision is no longer the metric; **filter recall is** — see §12.1.)
- **Context per hunk must be sufficient to decide.** `foo.bar()` — is this `bar` mine? —
  needs `foo`'s type, the very thing scope supplied. Unique names need almost no context;
  the ambiguous tail may need cross-file context no local window provides. The vote makes
  the easy bulk nearly free; it does not conjure binding info that isn't in front of the
  agent.
- **`?` is mandatory, not a nicety.** A forced binary on a genuine 50/50 is a confident-
  looking coin flip — the silent-wrong-edit failure, just faster. `?` triggers an *expand*
  pass (more context for that one hunk, re-vote), bounding reasoning to only the sites that
  need it. When the filter is high-confidence on every hunk, the vote can be skipped
  entirely.

> **Superseded by §12.2 (locality, not imports).** The import-gate below was the planned
> tight-round filter; it was dropped in favour of **locality** (modal-dir → top-segment →
> repo-wide), which is universal, free, and pure-ordering. The live tight round
> (`plan/commit --round tight`) gates on locality, not imports. The import-gate prose here
> is retained for rationale only; the import-resolution code it described has been deleted
> from the tree.

**The import-gate is lexical — no resolvers, no `scope` coupling (settled).** Step 3 gates on
a trigram match between the target's path/module tokens and the import-statement spans the
parsers already extract — not on a resolved import graph. This deletes edr's 15
`imports_<lang>.go` resolvers (which only consumed `scope.Result` as a carrier for import
decls anyway) and removes the last obstacle to deleting `scope` 100% (§12.2). One caveat
survives: the gate is **file-level and permissive** — in header-heavy C++ / large Python
packages it may filter little, so it is an *ordering* signal, not a precision guarantee. That
is fine (recall, not precision, is the metric — §6.2) and its filtering power is **unmeasured**
(§12.1).

### 6.2 Recall as iterative rounds — not a one-shot filter property

Because each vote is ~one output token, the agent can afford to look at *many* candidates —
so recall stops being a property the filter must nail in one shot and becomes a **search
rnav widens internally** — the round loop runs inside a single `refs`/`plan rename` call; the
agent votes per round but never orchestrates rounds across turns (§6.3):

1. tight round — locality-scoped (modal-dir → top-segment), high-precision bundle, vote fast
   (the original "lexical import-gate" was reversed to locality — §12.2);
2. wider round — drop the locality scope, name-match across the whole repo, vote the residual;
3. widest round — *every lexical occurrence of the token*, no filter at all;
4. stop when a round surfaces nothing new (loop-until-dry).

The round-3 ceiling matters: "vote on every textual occurrence of the name" is affordable at
one token each, so **recall for any site that contains the name as a token is bounded only by
the lexer finding the token — i.e. ~total.** This downgrades the filter's job from *be
complete* to *order candidates so the cheap precise rounds usually suffice* — a latency
optimization, not a correctness guarantee.

Two residuals survive widening (the alias-edge extractor, §4.1, shrinks the first):
- **No textual name match.** Re-exports/aliases (`export { Query as Q }` then `Q()`), method
  values, reflection/string dispatch, macro-generated calls. No round over `Query` finds a
  call written `Q(...)`; the token isn't there. rnav's **alias-edge extractor** (§4.1)
  recovers the *lexically-declared* subset — `export { Query as Q }`, `import ... as`,
  `using`, `alias_method` — by adding `Q` as a search token; what truly survives is value-
  flow / reflection / macro indirection, which scope did not reliably resolve either.
- **Input cost on hot names.** Output stays ~1 token/hunk, but the widest round on
  `get`/`Build` is thousands of context windows to *read*; prefill is cheap per token but not
  free, and context-window pressure is real. For a pathologically common identifier the full
  sweep can cost more (in input) than a binding check would.

### 6.3 Vote protocol & wire format

The load-bearing interaction; specified so §12.0 is runnable. One call returns the candidate
set, the agent returns one bit-vector, rnav drives any further rounds internally (§6.2).

**Presentation (input — prefilled, cacheable).** Candidates are an ordered list; ordering is
filter-confidence descending (tight-round survivors first). Each hunk:

```
[<id>] <file>:<line>  kind=<k>
  <ctx>          # default ctx: enclosing signature line + 2 lines each side of the match
```

`id` is positional and stable within the call.

**Vote (output — ~1 token/hunk).** The agent emits a single positional string over the ids:
`1` accept · `0` reject · `?` unsure. Six hunks -> e.g. `110?01`. **No ids in the output** —
position carries identity. This is the output-token optimization; do not switch to an
`id:bit` map.

**Expand.** Each `?` triggers a tool-internal expand pass: rnav re-renders only those hunks
with wider `ctx` (enclosing symbol full body, then the cross-file definition) and asks for a
re-vote over just the `?` positions. Bounded to 2 expand levels; a hunk still `?` after the
last level is returned as `unresolved` and treated as `0` at commit.

**Rounds (tool-internal, loop-until-dry).** Default is auto-widen: tight (import-gate on) ->
wide (gate off, repo-wide name match) -> widest (every lexical occurrence). Each round votes
only the *new* candidates the prior round did not surface; stop when a round adds nothing
accepted. `--round` pins one round for debugging.

**Commit.** `commit <handle> <accept_mask>`, where `accept_mask` is the concatenated final
votes (`?`/`unresolved` -> `0`). Output is tiny: a handle plus a bitstring.

## 7. Addressing — handles

`anchor`/all addressing resolves a symbol to the **shortest form that is both unique and
legible**, first match wins:

1. **bare name** — `BuildIndex` (most symbols; output-cheap *and* reconstructable from
   knowledge of the repo with zero lookup)
2. **name + container** — `store.BuildIndex` (add one nesting level at a time until unique;
   container nesting comes from the structural extraction rnav keeps, §5)
3. **hash handle** — shortest-unique prefix of `hash(file, qualified-name, kind)`, e.g.
   `a3f` — used **only** when no legible qualifier shorter than the hash disambiguates (the
   hot/ambiguous tail: `get` appearing 200 times, where `file:line:get` is the costly
   alternative)

Why the hybrid: 1-2 win on output tokens *and* survive context compaction (the agent
regenerates them by reasoning). 3 is output-cheapest for the ambiguous tail but opaque and
window-bound. `file:symbol` is always accepted as the durable explicit form — the right
fallback after a compaction drops the live mapping.

**Properties.** Identity-hash -> survives body edits; re-resolved by query -> survives line
drift; breaks on rename/move -> correct.

**Staleness — fail loud.** A hash handle *lengthens* when a newly-added symbol collides on
its prefix (git short-hash model): stable-modulo-collision, not immutable. A command handed a
now-ambiguous or stale handle **errors with a re-resolve hint** (the symbols it currently
matches) — never a silent wrong target. Treat handles as variable-length; never cache one
across an `index`.

## 8. Quality model — and what it does NOT cover

- **Read-back verify:** the agent re-reads; the structural engine reports well-formedness.
- **Golden-diff tests:** the planner is a pure `repo -> diff` function -> assert against
  golden patches.
- **Replace-identity property test:** replacing every symbol with its own text is
  byte-identical and re-parses -> proves edit-span boundaries.
- **Finishable lexers:** closed token grammars, exhaustively testable.

**The gap, stated plainly:** every test above validates *the splice mechanism* — that a
chosen edit is applied correctly and the result is well-formed. **None validates the
*selection* — which sites to rename.** Dropping scope moves risk precisely into selection:
a heuristic rename that misses a callsite, or hits a same-named unrelated symbol, produces
perfectly well-formed, golden-passing, identity-passing code that is *semantically wrong*.
Well-formed != correct. The quality model proves the easy half and is, by construction,
silent on the hard half. The acceptance vector (§6.1) is rnav's answer for *selection*: the
agent's per-hunk `1/0/?` vote verifies which sites are real, cheaply. That moves the
residual risk to one measurable axis — **filter recall**, the true sites the agent never
gets to vote on because the filter dropped them. This is the central unverified risk and it
is why §11.1 and §12.1 exist.

## 9. Carried over / deleted vs edr

| Deleted from edr | Caveat |
|---|---|
| `scope/` binding graph (~30k, 14 builders + builtins + namespace) | **100%** — no slice survives (§12.2) |
| `imports_<lang>.go` import resolvers (15) | replaced by a universal lexical import-gate (§6.1) |
| semantic write dispatch, cross-file rename, move/insert verbs | replaced by planner -> vote -> commit |
| full *parsers'* binding/semantic layer | the lexer + light structural extraction stays |
| staleness dirty-tracker | partly — external-change detection is the same job and must stay (§11.4) |
| session checkpoint/undo/build-state | git is the undo; delta-read dedup survives |

| Kept / reworked | Note |
|---|---|
| trigram + symbol/identifier index, walk | retrieval substrate |
| import-gate (lexical) | universal trigram match over extracted import spans; on-demand, no per-language resolver, no `scope` coupling (§6.1) |
| `internal/edit` Transaction | becomes the *only* mutation path — per-file atomic, NOT multi-file crash-atomic; commit adds a validate-all pre-check |
| `lexkit` (+ Scope/ScopeStack, receiver/import extraction) | already does the structural work rnav keeps |

### 9.1 Carry-over manifest (scaffold checklist)

Path-level plan for standing the new repo up from edr. **Copy** = lift mostly verbatim;
**Rewrite** = same role, new implementation; **Delete** = absent in rnav.

| edr path | action | notes |
|---|---|---|
| `internal/lexkit` | copy | the finishable lexer layer; foundation |
| `internal/codeindex/ondemand` (parsers, signatures, langs) | copy + extend | structural extraction stays; **add** import-span + alias-edge extractors (§4.1) |
| lexical import-gate | **new** | universal; trigram over extracted import spans, on-demand (§6.1) — no per-language code |
| `internal/codeindex/store` (trigram: format/build/query; walk) | copy | retrieval substrate |
| `internal/codeindex/staleness` | copy (trim) | keep external-change detection; drop the dirty-tracker write-log (§11.4) |
| `internal/edit` (Transaction, diff) | copy | becomes the ONLY mutation path; add the validate-all pre-check to `commit` |
| `internal/output` | copy | budgeted JSON+body; add vote-candidate + anticipatory renderers |
| `internal/cmdspec` | rewrite | drop the write category; locked v1 verbs (§5) |
| `internal/dispatch` | rewrite | enumerator handlers (orient/files/refs) + act handlers (focus, plan/commit); route through the §4A loop |
| `cmd/` (Cobra) | copy (slim) | rewire to the v1 registry |
| `internal/codeindex/store/imports_<lang>.go` (15) | **delete** | replaced by the universal lexical import-gate (§6.1); only used `scope.Result` as an import-decl carrier |
| `internal/scope` (~30k, 14 builders + builtins + namespace) | **delete (100%)** | the binding graph; no slice survives |
| semantic write dispatch, cross-file rename, move/insert verbs | delete | replaced by planner -> vote -> commit |
| `internal/session` checkpoint/undo/build-state | delete | git is undo; keep delta-read dedup only |
| Python in-process binding | copy (defer) | over the same dispatch core; the stateful `Plan` path is deferred (§5.1, §12.7) |

## 10. Empirical findings (and what they don't yet show)

Measured this session on real repos:
- **Edit-span residual ~0.00%** after a "scan-upward-over-trivia" helper (Go 47.7%->0%;
  abseil/nestjs/flask/gson ~16k symbols -> 0.00%; C++ -> 0% with 3 rules). *Measures span
  boundaries only — the easy, already-working part.*
- **Heuristic-refs raw noise** median: Python/Java ~1.0x, TypeScript ~1.5x, C++
  real-targets ~2.6x; C++ noise 72% `cross_file_unresolved`. *Raw and pre-filter — and
  with the §6.1 vote, raw noise is cheap to reject; the metric that matters, filter recall
  (§12.1), is unmeasured.*
- **Parser-free structural span recovery 69-81%** — gap is definitional (structural vs
  semantic span), not error.

### 10.1 — v2 measurement session (`experiments/vote/` harness)

Measured against ~85 real rename targets across Go, TypeScript and Ruby, using edr's
scope-correct rename as an oracle (caveats below):

- **Widest-round recall = 100%** — every scope-correct site is a textual token occurrence the
  lexical widest round finds; 0 misses across all 85 targets and three languages. This is the
  result the scope-graph deletion rests on: lexical + vote recovers the references the binding
  graph was built for.
- **Lexical *beats* scope on the case it was feared to lose.** On TS re-export barrels
  (`export { compute } from "./lib"`), edr's scope engine missed the real re-exports and
  hallucinated 7 references in unrelated projects; the lexical round got it exactly right. The
  feared residual-(a) (barrels, `alias_method`) turned out to be a *precision* problem (reject
  noise — the vote's job), not a recall problem: an alias defines a *new* name callers use, and
  that name doesn't change, so every real site still carries the token.
- **Locality is not a recall filter.** Same-directory scope retains only ~0.45–0.81 of the
  oracle, and as little as 0.03 on hot exported symbols (`Rel`). Use locality for ordering, not
  membership (§4A.2).
- **Candidate precision ~0.75 raw** (unfiltered grep), and the residual noise is almost
  entirely comments / string literals / non-source lines — removable by *classification* at
  zero recall cost. ~90% is a realistic target for the classification-filtered round; not yet
  built or measured.
- **Median (non-rename) edit:** the `plan→commit` addressing+splice helps *situationally* — big
  on ambiguous anchors (a 14-char `--in`-scoped anchor vs a ~60-char file-unique blob), nil
  when the anchor is already unique. The hash-guarded splice guarantees *faithful*, not
  *correct*: a stray-newline authoring slip applied cleanly and still compiled. The vote's leap
  is bounded to multi-site *selection*; normal edits get modestly nicer plumbing, not a new
  capability.

**Oracle caveat (important):** edr's scope engine — the oracle — is itself unreliable on common
names (it conflated same-named symbols across unrelated fixtures every time). So recall-vs-edr
is a *lower bound* ("rnav ≥ edr"), not certified completeness. For trustworthy §12.0/§12.1
numbers the oracle must be **build-based** (apply the rename, compile), not edr.

**Untested:** true token-hidden dispatch (`send(:x)`, reflection, macros) — absent from the
fixture corpus, so the detect-and-warn posture (§11.1, §12.1) is neither confirmed nor refuted.
And the *surfaced*-vote / triage bet (§4A.1) is unmeasured.

### 10.2 — Phase-0 gate status

- **12.0 (vote accuracy):** 6-target hand-voted run (127 candidates, low→high noise).
  **Cost metrics PASS decisively: 1.0 token/hunk and 0% `?`-rate on every target** (bar ≤1.3,
  <10%) — the output-economy bet is confirmed across noise levels. **Accuracy vs the `refs-to`
  oracle is confounded, exactly as §10.1 predicted:** clean (non-alias) targets scored
  precision/recall 1.0, but alias/interface targets diverged *because the oracle is wrong*, not
  the vote — `refs-to` over-includes alias-var callers that don't change on rename (Query
  R=0.33, DirFiles R=0.75) and under-includes the interface decl a rename must touch (GetSymbol
  P=0.93). So the run **proves `refs-to` is the wrong instrument** for the accuracy bar. To
  certify accuracy, switch to a **build-based oracle** (apply rename → compile) — which is also
  exactly what `commit --verify` provides inline in production. Cost retired; accuracy pending
  the build-based oracle (or accepted inline via `--verify`).
  **Dogfooding caveat (edr, `Query→Lookup`): `--verify` validates CONSISTENCY, not INTENT.**
  A globally-consistent over-rename *builds*. Accept-all of `Query` renamed the `store.Query`
  function AND the same-named `codeindex.Query` alias (+ all its callers) → built fine; the
  discriminated vote renamed only `store.Query` and kept the alias → also built. Both compile;
  they differ in *intent*, which only the vote encodes. So `--verify` catches *inconsistent*
  votes (missed site → undefined, name collision) but NOT a consistent over-rename. This is §8
  ("well-formed ≠ correct") made concrete: the build is a real but partial backstop — the agent's
  vote, not `--verify`, is what carries which symbol was meant. (The hunk-granular splice handled
  the same-line `Query = store.Query` correctly: reject the LHS var, accept the RHS reference.)
  **Native rnav reproduction (build-verified, no edr in the loop): `codeindex.Tracker`.**
  `codeindex.Tracker` is a type *alias* of `staleness.Tracker`; `plan rename Tracker` renders 12
  candidate hunks mixing both symbols (the alias decl + its `*Tracker` return-type use, vs the
  real `staleness.Tracker` struct + its 9 methods). The **discriminated vote** (mask
  `101000000000`, 2/12 hunks) renamed only the alias and left `staleness.Tracker` untouched →
  `build+vet OK`; **accept-all** (12/12) additionally renamed the underlying struct + methods →
  *also* `build+vet OK` (globally consistent over-rename). Same alias-collision finding as
  `Query→Lookup`, now confirmed end-to-end through rnav's own `commit --verify`, and again the
  same-line `Tracker = staleness.Tracker` split correctly (accept LHS alias-name [0], reject RHS
  `staleness.Tracker` [1]). This is the §12.0 accuracy demonstration the build-based oracle
  (`experiments/buildoracle.sh`) cannot make alone: the oracle scores *consistency*, the vote
  carries *intent*.)

- **12.1 (recall residual):** widest-round recall validated at 100% on Go/TS/Ruby; residual-(a)
  untested; input-cost on hot names measured (large at widest scope, collapses with the tight
  round). **Partially retired.**
- **12.2 (lexical import-gate): REVERSED — dropped in favor of locality.** The import-gate
  was the planned tight-round filter (§6.1/§6.2), but imports are not a clean *cross-language*
  signal: C/C++ `#include` is textual + transitive, Ruby has autoload/metaprogramming, dynamic
  languages have none, and same-file/same-package refs import nothing in *any* language (§6.1
  even hedged: "ordering signal, not a precision guarantee"). The tight round is now built on
  **locality** (modal directory → same top-level segment → repo-wide), which IS universal (every
  language has files/dirs), free (paths are in hand), and pure-ordering (zero recall cost; the
  widest round is the backstop). Implemented as `plan/commit --round tight|wide|widest`. The
  import-gate survives only as an optional, deferred precision booster for import-clean languages
  — not a requirement, maybe never. So §6.1/§6.2's import-gate prose is superseded by locality.
- **12.3 / 12.6 (incremental index, C++ templates):** untouched.

Per §13, the edit half is **not yet greenlit** — the gates above are not fully retired.
*(Historical: superseded. The edit half has since shipped and is dogfooded — see the
implementation-status note at the top of this doc. This sentence records the Phase-0 state.)*

**Honest framing:** these prove the *uncontested* half (read/navigation, span boundaries) and
now the *recall* half (lexical widest round = total recall). Still contested and unmeasured:
vote accuracy at scale, the surfaced-triage bet, multi-file atomicity, the incremental index —
deferred to §11/§12.

## 11. Known risks & honest limitations

1. **Selection correctness rides on filter recall + agent classification (the deepest
   risk).** rnav delivers the capability edr's scope graph was *built for* — cross-language
   rename — without the binding graph, by having the agent vote `1/0/?` per candidate hunk
   (§6.1). The vote makes the *output* cost cheap (~one token per hunk), so the old "100
   callsites is ruinous to read-verify" worry is largely answered. And because the agent can
   *widen* the candidate set across rounds (§6.2), recall is a dial, not a one-shot bet — it
   is ~total for any site that contains the name as a token. What actually remains is the two
   residuals widening cannot reach: (a) **indirection with no textual name match** —
   aliases/re-exports, method values, reflection, macro-generated calls (the alias-edge job
   scope did); (b) **input cost on hot names** — the widest round on a very common identifier
   is cheap in output but heavy in read/prefill. rnav handles the lexically-declared part of
   (a) with the alias-edge extractor (§4.1); the irreducible remainder (value-flow,
   reflection, macros) gets detect-and-warn, not a binding slice. §12.0/§12.1 must measure
   this before the edit half is trusted.
   Note: scope existed to make rename *possible across languages*, not to dodge a read-back
   cost — so this is a bet on doing the same job cheaper, not on reversing an optimization.
   **Must be measured before building the edit half (§12.0).**
2. **Incremental index is real work, not a corollary of "derived data."** Bounded reparse of
   touched files is the plan, but cross-file derived data (ref counts) invalidates
   non-locally; getting this cheap and correct is its own task. (The import graph no longer
   contributes: it is an on-demand lexical gate, §6.1, with no persistent cross-file
   structure to invalidate.)
3. **No multi-file crash-atomicity** without a journal/WAL. Per-file atomic + recovery is the
   current ceiling.
4. **Concurrency is unaddressed.** Two rnav processes, or rnav + the user's editor + a
   `git apply`, racing on commit/index: no locking or fencing model. And you cannot both
   delete the dirty-tracker and keep external-change detection — they overlap.
5. **Scope-drop risk is not C++-only.** Dynamic dispatch (Ruby/Python duck-typing),
   overloads (Java/C++), and re-exports/barrels (TS) lose the semantic backstop. The alias-
   edge extractor (§4.1) recovers *lexically-declared* re-exports/aliases; what remains is
   runtime / value-flow indirection, where refs will over- or under-match. The doc previously
   named only C++.

## 12. Open questions / gates (ordered)

- **12.0 — Acceptance-vote cost + accuracy experiment (do before building the edit half).**
  Drive real multi-file renames through the §6.1/§6.3 vote: feed deliberately-noisy candidate
  hunks, measure (i) *output* tokens/turns (should be ~1/hunk + expand tail), and (ii) vote
  accuracy vs. ground truth, including the `?`/expand rate. This prices §11.1 — confirms the
  output cost actually collapses and the agent classifies reliably.
  **Protocol.** Corpus: the edr eval corpus (`scripts/eval/setup.sh`, ~30 repos). Oracle:
  edr's scope-correct rename site-set per target. Harness: render candidates in the §6.3 wire
  format, capture the model's bit-vector, score precision/recall vs. oracle, log output tokens
  + expand rounds. **Pass:** median output <= 1.3 tokens/hunk, vote precision/recall >= 0.98
  on accepted sites, `?` rate < 10%. Fail any -> the edit half is not yet trusted.
- **12.1 — Recall residual after widening (re-pointed).** With the §6.1 vote and §6.2
  rounds, textual recall is ~total; the metric that matters is what *survives widening* — the
  two §11.1 residuals. Measure against **edr's existing scope-correct rename as the oracle**:
  run the widest round over the same targets across the eval corpus and diff site-sets. Every
  miss should fall into (a) no-textual-match indirection or (b) too-expensive-to-sweep. With
  `scope` already deleted (§12.2), (a)'s size and language-distribution decides only whether
  the lexical alias-edge extractor (§4.1) suffices or some languages also need detect-and-warn
  — never a binding slice.
  **Protocol.** Same corpus + oracle as 12.0. For each rename target run the widest round
  (every lexical occurrence) **plus the alias-edge extractor (§4.1)**, diff its site-set
  against the oracle, bucket each miss as (a) no-textual-match-and-not-an-alias-edge or (b)
  cost-excluded, tabulate by language. Also record, per target, the **input** tokens to
  render + read the widest round (its prefill/read cost), tabulated against identifier
  frequency — the input-side complement to 12.0's output-side numbers; without it (b) has no
  threshold and "cost-excluded" is an assertion, not a measurement. **Decision rule — (a):**
  if (a) is near-zero, the lexical
  alias-edge extractor suffices; if (a) is non-trivial in some language (TS value-flow, Ruby
  metaprogramming), add **detect-and-warn** there (flag a possibly-incomplete rename) — *not*
  a scope slice, which did not resolve those edges reliably either. **Decision rule — (b):**
  set a per-target input ceiling; above it — the hot-name tail (`get`/`Client`/`New`) — rnav
  **caps the widest round and emits detect-and-warn** instead of sweeping every occurrence,
  so input cost is bounded by design and the residual is a flagged-incomplete rename, not an
  unbounded read. **Pass:** the widest round stays under the ceiling for all but a small,
  named hot-identifier tail.
- **12.2 — Import graph: lexical gate, no resolvers (DECIDED).** edr's `imports_<lang>.go`
  resolvers only consumed `scope.Result` as a carrier for `KindImport` decls — import *path
  strings*, which the ondemand parsers already extract independently. So the refs import-gate
  does **not** need resolved import edges: it gates on a trigram match between the target's
  path/module tokens and the extracted import-statement spans (§6.1). Consequences: the 15
  resolvers are **deleted**, `scope` is deleted **100%** (no surviving slice), and the
  persistent cross-file import graph is gone (the gate is computed on demand, helping §11.2).
  Precise import resolution returns only if a *user-facing* import-graph nav feature earns it
  — gated separately, not needed for v1.
- **12.3 — Incremental-index feasibility.** Bounded reparse + cross-file invalidation, cheap
  and correct.
- **12.4 — Is the staging buffer worth its state?** Ship a one-shot `plan -> commit` (splice,
  no buffer) first; instrument modify-vs-apply-wholesale frequency to decide whether the
  staging-buffer state machine earns its keep. Note the Python API (§5.1) already gets
  compose-without-persistence for free — the buffer is a live `Plan` object — so this gate is
  really "does the *CLI* need persistent buffer state," not "does composition.
- **12.5 — Which lexical labels earn their keep?** Start with structural blocks + identifier
  index; add name/kind labels only where they measurably cut agent tokens/turns.
- **12.6 — Multi-line C++ templates/macros** on a real corpus via replace-identity.
- **12.7 — Does the Python API earn a second surface?** The acceptance vote is inherently
  LLM-in-the-loop (§5.1), so the interactive rename/edit path is CLI/tool-native and needs no
  script. Ship CLI-only first; add the Python binding only if a *deterministic-bulk* use case
  (predicate-driven, no per-hunk judgment) actually shows up and the CLI proves clumsy for it.
  Default expectation: deferred, maybe never.

## 13. Build phases (risk-ordered)

- **Phase 0 — gates.** 12.0 (agent-cost experiment), 12.1 (recall residual after the
  alias-edge extractor), 12.3 (incremental index), 12.6 (replace-identity on real corpus).
  (12.2 is decided — lexical import-gate, no resolvers.) Retire the contested claims before
  committing to delete 30k LOC and build the edit half.
- **Phase 1 — read core.** Lexers + structural engine + index + `orient`/`focus`/`files`.
  Proven value; foundation for everything.
- **Phase 2 — addressing + refs.** Handles, heuristic `refs` + classification filter (§4A.2),
  `orient --address`, the surfaced-vote ballot (§4A.1).
- **Phase 3 — edit compiler.** Pure planner + rnav's own hermetic splice (validate-all-then-
  write-all). Golden-diff tests. Index refresh reuses the existing external-change reparse, so
  no new precise-reindex machinery yet. (`emit` deferred — §5.)
- **Phase 4 — commit optimizations.** Precise in-process re-index of touched files + the
  staging-buffer state machine — gated on 12.3/12.4. Multi-file journaling only if 12.0 shows
  it's needed.
- **Throughout.** Dogfood; replace-identity + golden tests green before each phase lands.

## 14. Non-goals

- Not a deterministic standalone refactoring engine for CI/non-agent use (agent-only).
- Not a semantic analyzer / type checker / LSP. No binding resolution.
- Not a write tool the agent must trust blindly — every mutation is a reviewable plan.
