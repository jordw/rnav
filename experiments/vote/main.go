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

  prepare  render the widest-round candidates in the §6.3 wire format (blind),
           for a voter to read and produce a 1/0/? bit-vector.
  score    apply the voted subset as a rename in a throwaway worktree and
           BUILD it — a clean compile means the vote was complete + consistent
           (DESIGN.md §12.0 build oracle). Emits cost metrics + the build result.
  survey   deterministic widest-round volume (no voter, no oracle) for each
           file:symbol read from stdin; emits per-target JSONL + a summary.

Flags must precede the subcommand. All subcommands need git; score also needs
the project's build (an executable .rnav/verify, else $RNAV_VERIFY_CMD, else
`+"`go build ./...`"+` for a Go module). No edr dependency.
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

	// survey reads targets from stdin; no positional target arg.
	if sub == "survey" {
		runSurvey(*root, *ctx, *hot)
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
		s, err := scoreVote(*root, t, vote)
		if err != nil {
			fmt.Fprintln(os.Stderr, "vote:", err)
			os.Exit(1)
		}
		if s.NCandidates != 0 && len(vote) != s.NCandidates {
			fmt.Fprintf(os.Stderr, "vote: warning: vote length %d != %d candidates (extra ignored / missing treated as 0)\n", len(vote), s.NCandidates)
		}
		out, _ := json.MarshalIndent(s, "", "  ")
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
