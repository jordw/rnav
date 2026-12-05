package dispatch

// flagSpec is the set of flags one command (or one plan/commit subcommand)
// accepts. It is the single gate for unknown flags (checkCmdFlags), and
// flags_test.go ties it to the help surface in cmdspec: help can't advertise
// a flag a command rejects, or leave out one it accepts.
type flagSpec struct {
	values []string // flags that take a value (the next argument)
	bools  []string // flags that stand alone; "--verify" also admits --verify=<mode>
	hidden []string // accepted, never advertised (retired no-ops kept for old scripts)
	// dashArgs: a lone "-x" is a positional argument, not a flag (set's
	// value may be "-5"); only "--x" is checked.
	dashArgs bool
}

var flagSpecs = map[string]flagSpec{
	"orient":  {values: []string{"--grep", "--glob", "--in", "--lang", "--kind"}, bools: []string{"--address", "--ballot"}},
	"focus":   {values: []string{"--pad"}},
	"files":   {values: []string{"--context", "--in"}, bools: []string{"--ballot", "--word", "--regex", "--json", "--in-loop"}},
	"refs":    {values: []string{"--in"}, bools: []string{"--ballot", "--json", "--in-loop"}},
	"changed": {values: []string{"--since", "--in"}, bools: []string{"--json"}},

	"plan rename":  {values: []string{"--in", "--round", "--expand", "--to"}, bools: []string{"--substring"}, hidden: []string{"--include-text"}},
	"plan replace": {values: []string{"--in", "--old", "--new", "--edits"}, bools: []string{"--all"}},
	"plan drop":    {values: []string{"--in", "--match"}},
	"plan set":     {values: []string{"--value"}, bools: []string{"--string", "--create", "--delete"}, dashArgs: true},

	"commit rename":  {values: []string{"--in", "--round", "--to"}, bools: []string{"--force", "--substring", "--code", "--verify"}, hidden: []string{"--include-text"}},
	"commit replace": {values: []string{"--in", "--old", "--new", "--edits"}, bools: []string{"--all", "--verify"}},
	"commit drop":    {values: []string{"--in", "--match"}, bools: []string{"--force", "--verify"}},
	"commit insert":  {values: []string{"--after", "--before", "--content"}, bools: []string{"--verify"}},
	"commit create":  {values: []string{"--content"}, bools: []string{"--verify"}},
	"commit set":     {values: []string{"--value"}, bools: []string{"--string", "--create", "--delete", "--verify"}, dashArgs: true},

	"install": {values: []string{"--target"}, bools: []string{"--uninstall", "--print", "--dry-run"}},
	"verify":  {bools: []string{"--detect", "--save", "--related"}},
}

// checkCmdFlags exits 2 on a flag cmd doesn't accept (flagSpecs).
func checkCmdFlags(cmd string, args []string) {
	spec, ok := flagSpecs[cmd]
	if !ok {
		panic("rnav: no flagSpec for " + cmd) // a bug: flags_test covers every command
	}
	bools := append(append([]string{}, spec.bools...), spec.hidden...)
	checkFlagsIn(cmd, args, spec.values, bools, spec.dashArgs)
}
