package main

import (
	"bufio"
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"strings"
)

func usage() {
	fmt.Fprint(os.Stderr, `vote — DESIGN.md §12.0 acceptance-vote harness

Usage:
  vote [-root DIR] [-ctx N] prepare <file:symbol>
  vote [-root DIR] [-ctx N] score   <file:symbol> <bitstring>

  vote [-root DIR] [-ctx N] [-hot N] survey   < targets.txt

  prepare  render the widest-round candidates in the §6.3 wire format (blind:
           no oracle shown), for a voter to read and produce a 1/0/? bit-vector.
  score    grade a bit-vector against edr's scope-correct oracle.
  survey   deterministic widest-round volume (no voter, no oracle) for each
           file:symbol read from stdin; emits per-target JSONL + a summary.

Flags must precede the subcommand. prepare/score require edr and git on PATH;
survey requires only git.
`)
	os.Exit(2)
}

func main() {
	root := flag.String("root", ".", "repository root")
	ctx := flag.Int("ctx", 2, "context lines each side of the match")
	hot := flag.Int("hot", 40, "candidate count above which a target is 'hot' (§12.1 residual b)")
	flag.Usage = usage
	flag.Parse()

	args := flag.Args()
	if len(args) < 1 {
		usage()
	}
	sub := args[0]

	// survey and recall read targets from stdin; no positional target arg.
	if sub == "survey" {
		runSurvey(*root, *ctx, *hot)
		return
	}
	if sub == "recall" {
		runRecall(*root)
		return
	}

	if len(args) < 2 {
		usage()
	}
	t, err := parseTarget(args[1])
	if err != nil {
		fmt.Fprintln(os.Stderr, "vote:", err)
		os.Exit(2)
	}

	switch sub {
	case "prepare":
		cands, err := widestRound(*root, t)
		if err != nil {
			fmt.Fprintln(os.Stderr, "vote:", err)
			os.Exit(1)
		}
		fmt.Print(renderWire(*root, cands, *ctx))
		fmt.Fprintf(os.Stderr,
			"\n# %d candidates. Emit a positional vote (1 accept / 0 reject / ? unsure), then:\n#   vote -root %s score %s <bitstring>\n",
			len(cands), *root, args[1])

	case "score":
		if len(args) < 3 {
			usage()
		}
		vote := args[2]
		cands, err := widestRound(*root, t)
		if err != nil {
			fmt.Fprintln(os.Stderr, "vote:", err)
			os.Exit(1)
		}
		oracle, err := oracleSites(*root, t)
		if err != nil {
			fmt.Fprintln(os.Stderr, "vote:", err)
			os.Exit(1)
		}
		if len(vote) != len(cands) {
			fmt.Fprintf(os.Stderr, "vote: warning: vote length %d != %d candidates (extra rejected / missing treated as 0)\n", len(vote), len(cands))
		}
		out, _ := json.MarshalIndent(computeScore(args[1], cands, oracle, vote), "", "  ")
		fmt.Println(string(out))

	default:
		usage()
	}
}

// runSurvey reads `file:symbol` targets (one per line, blanks and # comments
// skipped) from stdin and reports the deterministic widest-round volume of each,
// followed by a distribution summary.
func runSurvey(root string, ctx, hot int) {
	var rows []SurveyRow
	sc := bufio.NewScanner(os.Stdin)
	sc.Buffer(make([]byte, 0, 1<<16), 1<<20)
	for sc.Scan() {
		line := strings.TrimSpace(sc.Text())
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		t, err := parseTarget(line)
		if err != nil {
			fmt.Fprintln(os.Stderr, "vote: skip:", err)
			continue
		}
		row, err := surveyOne(root, t, ctx)
		if err != nil {
			fmt.Fprintf(os.Stderr, "vote: skip %s: %v\n", line, err)
			continue
		}
		rows = append(rows, row)
		out, _ := json.Marshal(row)
		fmt.Println(string(out))
	}
	sum, _ := json.MarshalIndent(summarize(rows, hot), "", "  ")
	fmt.Fprintln(os.Stderr, "\n# summary:")
	fmt.Fprintln(os.Stderr, string(sum))
}

// runRecall reads `file:symbol` targets from stdin and reports, per target, what
// fraction of edr's scope-correct oracle each locality scope retains — the
// completeness check the volume survey cannot answer. Emits per-target JSONL
// plus an aggregate (mean dir/repo recall, and the count of targets where the
// cheap dir scope drops a real oracle ref).
func runRecall(root string) {
	var rows []RecallRow
	sc := bufio.NewScanner(os.Stdin)
	sc.Buffer(make([]byte, 0, 1<<16), 1<<20)
	for sc.Scan() {
		line := strings.TrimSpace(sc.Text())
		if line == "" || strings.HasPrefix(line, "#") {
			continue
		}
		t, err := parseTarget(line)
		if err != nil {
			fmt.Fprintln(os.Stderr, "vote: skip:", err)
			continue
		}
		row, err := recallOne(root, t)
		if err != nil {
			fmt.Fprintf(os.Stderr, "vote: skip %s: %v\n", line, err)
			continue
		}
		rows = append(rows, row)
		out, _ := json.Marshal(row)
		fmt.Println(string(out))
	}

	var sumDir, sumRepo float64
	dirIncomplete, repoIncomplete := 0, 0
	for _, r := range rows {
		sumDir += r.DirRecall
		sumRepo += r.RepoRecall
		if r.DirRecall < 1.0 {
			dirIncomplete++
		}
		if r.RepoRecall < 1.0 {
			repoIncomplete++
		}
	}
	agg := map[string]any{"n_targets": len(rows)}
	if len(rows) > 0 {
		agg["mean_dir_recall"] = sumDir / float64(len(rows))
		agg["mean_repo_recall"] = sumRepo / float64(len(rows))
		agg["dir_incomplete"] = dirIncomplete   // targets where dir scope misses an oracle ref
		agg["repo_incomplete"] = repoIncomplete // misses even at widest = §12.1 residual (a)
	}
	out, _ := json.MarshalIndent(agg, "", "  ")
	fmt.Fprintln(os.Stderr, "\n# summary:")
	fmt.Fprintln(os.Stderr, string(out))
}
