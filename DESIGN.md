# rnav — Design

> Status: **implementation spec (v1)**, hardened by adversarial review against the edr
> codebase. Successor to `edr`; new repo to follow.
>
> Rationale lives in §1-§4 and §8-§11. The **buildable contract** lives in §5 (command
> surface), §5.2 (data model), §6.3 (vote wire format), §7 (handle resolution), §9.1
> (carry-over manifest) and §12 (gate protocols).
>
> Settled since the design draft: no CLI staging buffer (§5/§5.1); vote rounds are
> tool-internal (§6.2/§6.3); handles are shortest-legible-disambiguator with a
> `file:symbol` fallback (§7); `commit --verify` exists (§5); the import graph is a universal
> **lexical import-gate** with no per-language resolvers and no `scope` coupling (§6.1,
> §12.2), so `scope/` is deleted 100%. The architectural surface is settled; the remaining
> unknowns are the **empirical gates** in §12 (vote cost/accuracy 12.0, recall residual
> 12.1), not design forks.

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
- **Tiny config `langConfig`/`langByExt`** — four facts per language: `id`, container style
  (brace / indent / keyword), `containerClose` (`"end"` for Ruby), `methodsOutside` (Go).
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

## 5. Command surface

Verbs are **locked for v1** (the registry is the first file written). Everything is
one-shot and stateless: there is **no server-side staging buffer** (a `Plan` is a value the
agent holds and hands back to `commit` — §5.2).

**Read (pure):**

| Command | Args / flags | Returns |
|---|---|---|
| `orient [path]` | `--grep <re>`, `--body <str>`, `--glob`, `--lang`, `--kind`, `--budget <n>` | overview / symbol list |
| `focus <target>` | `target = handle \| file \| file:symbol \| file:a-b`; `--sig`, `--skeleton`, `--expand deps`, `--budget <n>` | region + anticipatory context |
| `files <pattern>` | fulltext, or path-glob (auto-detected when pattern has `**`/`*/`) | matches |
| `refs <target>` | `--round tight\|wide\|widest` (default: auto-widen, §6.2); `--budget <n>` | candidate hunks for the vote (§6.3) |
| `anchor <target>` | — | minimal unique address for the symbol (§7) |

**Edit (one-shot `plan -> commit`; no CLI buffer):**

| Command | Args / flags | Effect |
|---|---|---|
| `plan <intent>` | `--in <target>`, `--files <glob>`; intent = a mechanical edit (`replace` / `drop` / `move` / `rename`) | compiles `(repo,intent) -> Plan` (§5.2); **mutates nothing**; prints the plan as a diff + a plan `handle` |
| `commit <handle> [accept_mask]` | `--verify` (build/typecheck after splice), `--dry-run` | re-derive the Plan from the handle (pure), check `repo_guard`, **validate-all-pre-hashes then write-all** splice, reparse touched files |
| `emit <handle>` | `-o <file>` | render the Plan as a unified-diff *artifact* — review/interop only, **never** an apply path (rnav never shells out to mutate) |

`rename` is `plan rename Old->New` driven by the vote loop (§6.1/§6.3): `plan` emits ordered
candidate hunks, the agent returns a vote bit-vector, `commit <handle> <mask>` applies the
accepted set. `accept_mask` defaults to all-accept for non-rename mechanical edits. Prefer
`commit --verify` for any rename — it is the cheapest real correctness signal (well-formed
!= compiles), and read-back alone does not catch type errors.

**Meta:** `index` (full or touched-file reparse), `status` (index freshness +
external-change detection).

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
  repo_guard  uint64   // hash over the touched-file set + their content hashes, at plan time
  handle      string   // shortest-unique prefix of hash(intent, repo_guard) (§7)
  hunks       []Hunk   // ordered; id == index
}
```

`commit(handle | intent, accept_mask)`:
1. re-derive the Plan from the intent (pure planner over the **current** repo);
2. check `repo_guard` still matches — if not, the repo moved under the plan: **fail loud**,
   re-plan (never apply a stale plan);
3. **validate-all** every accepted hunk's `pre_hash` across all files, **then write-all** via
   the `internal/edit` Transaction splice.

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

1. tight round — lexical import-gate on, high-precision bundle, vote fast;
2. wider round — drop the import-gate, name-match across the whole repo, vote the residual;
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
| `internal/dispatch` | rewrite | read handlers port; edit handlers become `plan`/`commit`/`emit` |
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

**Honest framing:** these prove the *uncontested* half (read/navigation, span boundaries).
Every *contested* claim — filter sufficiency, agent-verification cost, multi-file
atomicity, incremental index — is deferred to §11/§12 and not yet measured.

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
- **Phase 2 — addressing + refs.** Handles, heuristic `refs` + capped filter, `anchor`.
- **Phase 3 — edit compiler.** Pure planner + rnav's own hermetic splice (validate-all-then-
  write-all) + the `emit` diff artifact. Golden-diff tests. Index refresh reuses the existing
  external-change reparse, so no new precise-reindex machinery yet.
- **Phase 4 — commit optimizations.** Precise in-process re-index of touched files + the
  staging-buffer state machine — gated on 12.3/12.4. Multi-file journaling only if 12.0 shows
  it's needed.
- **Throughout.** Dogfood; replace-identity + golden tests green before each phase lands.

## 14. Non-goals

- Not a deterministic standalone refactoring engine for CI/non-agent use (agent-only).
- Not a semantic analyzer / type checker / LSP. No binding resolution.
- Not a write tool the agent must trust blindly — every mutation is a reviewable plan.
