package dispatch

import (
	"os"
	"os/exec"
	"sort"
	"strings"
	"testing"

	"github.com/jordw/rnav/internal/cmdspec"
)

// The help surface (cmdspec Flags) and what each command accepts
// (flagSpecs, the gate checkCmdFlags enforces) are the same set: help can't
// advertise a flag a command rejects, or leave out one it accepts. A
// plan/commit flag counts as accepted if any of their subcommands takes it.
func TestHelpFlagsMatchAcceptedFlags(t *testing.T) {
	for _, cmd := range cmdspec.Registry {
		advertised := map[string]bool{} // name -> takes a value
		for _, f := range cmd.Flags {
			if strings.Contains(f.Name, "=") { // --verify=related: a mode of --verify
				continue
			}
			advertised["--"+f.Name] = f.Arg != ""
		}
		accepted := map[string]bool{}
		var hidden []string
		for key, spec := range flagSpecs {
			if key != cmd.Name && !strings.HasPrefix(key, cmd.Name+" ") {
				continue
			}
			for _, v := range spec.values {
				if takesValue, seen := accepted[v]; seen && !takesValue {
					t.Errorf("%s: %s takes a value in %q but not in another subcommand", cmd.Name, v, key)
				}
				accepted[v] = true
			}
			for _, b := range spec.bools {
				if takesValue, seen := accepted[b]; seen && takesValue {
					t.Errorf("%s: %s is a switch in %q but takes a value in another subcommand", cmd.Name, b, key)
				}
				accepted[b] = false
			}
			hidden = append(hidden, spec.hidden...)
		}
		for name, takesValue := range advertised {
			acc, ok := accepted[name]
			switch {
			case !ok:
				t.Errorf("rnav %s: help advertises %s, but the command rejects it", cmd.Name, name)
			case acc != takesValue:
				t.Errorf("rnav %s %s: help says takes-a-value=%v, the command parses it as %v", cmd.Name, name, takesValue, acc)
			}
		}
		var missing []string
		for name := range accepted {
			if _, ok := advertised[name]; !ok {
				missing = append(missing, name)
			}
		}
		sort.Strings(missing)
		for _, name := range missing {
			t.Errorf("rnav %s: accepts %s, but help doesn't list it", cmd.Name, name)
		}
		for _, h := range hidden {
			if _, ok := advertised[h]; ok {
				t.Errorf("rnav %s: %s is marked hidden but help lists it", cmd.Name, h)
			}
		}
	}
	// Every spec belongs to a registered command.
	for key := range flagSpecs {
		if cmdspec.Lookup(strings.Fields(key)[0]) == nil {
			t.Errorf("flagSpecs[%q]: no such command", key)
		}
	}
}

// TestFlagsHelper is the subprocess body for TestCheckCmdFlags (a rejected
// flag exits the process).
func TestFlagsHelper(t *testing.T) {
	a := os.Getenv("RNAV_FLAGS_HELPER")
	if a == "" {
		return
	}
	parts := strings.Split(a, "\x1f")
	checkCmdFlags(parts[0], parts[1:])
	os.Exit(0)
}

func TestCheckCmdFlags(t *testing.T) {
	for _, c := range []struct {
		args []string
		want int
	}{
		{[]string{"files", "Foo", "--json"}, 0},
		{[]string{"files", "Foo", "--verify"}, 2}, // --verify belongs to commit only
		{[]string{"plan replace", "--old", "-x", "--new", "y", "--verify"}, 2},
		{[]string{"commit replace", "--old", "-x", "--new", "y", "--verify=related"}, 0},
		{[]string{"commit set", "set", "a.json", "n", "-5", "--verify"}, 0}, // "-5" is the value
		{[]string{"commit set", "set", "a.json", "n", "5", "--bogus"}, 2},
		{[]string{"plan rename", "Old", "--to", "New", "--include-text"}, 0}, // retired, still accepted
		{[]string{"focus", "a.go", "--pad", "3"}, 0},
		{[]string{"orient", "X", "--kind", "function", "--nope"}, 2},
	} {
		cmd := exec.Command(os.Args[0], "-test.run=TestFlagsHelper", "-test.count=1")
		cmd.Env = append(os.Environ(), "RNAV_FLAGS_HELPER="+strings.Join(c.args, "\x1f"))
		var stderr strings.Builder
		cmd.Stderr = &stderr
		got := 0
		if err := cmd.Run(); err != nil {
			ee, ok := err.(*exec.ExitError)
			if !ok {
				t.Fatal(err)
			}
			got = ee.ExitCode()
		}
		if got != c.want {
			t.Errorf("%q: exit %d, want %d (%s)", c.args, got, c.want, stderr.String())
		}
	}
}
