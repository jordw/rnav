package main

import (
	"encoding/json"
	"flag"
	"fmt"
	"os"
)

func usage() {
	fmt.Fprint(os.Stderr, `vote — DESIGN.md §12.0 acceptance-vote harness

Usage:
  vote [-root DIR] [-ctx N] prepare <file:symbol>
  vote [-root DIR] [-ctx N] score   <file:symbol> <bitstring>

  prepare  render the widest-round candidates in the §6.3 wire format (blind:
           no oracle shown), for a voter to read and produce a 1/0/? bit-vector.
  score    grade a bit-vector against edr's scope-correct oracle.

Flags must precede the subcommand. Requires edr and git on PATH.
`)
	os.Exit(2)
}

func main() {
	root := flag.String("root", ".", "repository root")
	ctx := flag.Int("ctx", 2, "context lines each side of the match")
	flag.Usage = usage
	flag.Parse()

	args := flag.Args()
	if len(args) < 2 {
		usage()
	}
	sub := args[0]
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
