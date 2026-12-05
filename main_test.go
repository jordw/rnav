package main

import (
	"runtime/debug"
	"strings"
	"testing"

	"github.com/jordw/rnav/internal/cmdspec"
)

// The installed cheatsheet points at `rnav help <topic>`; every topic it names
// must exist, every topic must be named there, and every alias must land on a
// real topic — otherwise the short cheatsheet sends agents to a dead end.
func TestHelpTopicsMatchCheatsheet(t *testing.T) {
	topics := helpTopics()
	if len(topics) == 0 {
		t.Fatal("no embedded help topics")
	}
	have := map[string]bool{}
	for _, tp := range topics {
		have[tp] = true
		if !strings.Contains(agentDoc, tp) {
			t.Errorf("AGENTS.md doesn't mention help topic %q", tp)
		}
	}
	for alias, tp := range helpAliases {
		if !have[tp] {
			t.Errorf("alias %q points at missing topic %q", alias, tp)
		}
		if have[alias] {
			t.Errorf("alias %q shadows a real topic", alias)
		}
	}
	const marker = "`rnav help <topic>` — "
	i := strings.Index(agentDoc, marker)
	if i < 0 {
		t.Fatalf("AGENTS.md lost its topic list (%q)", marker)
	}
	list := agentDoc[i+len(marker):]
	list = list[:strings.Index(list, ".")]
	for _, name := range strings.Split(list, ",") {
		name = strings.TrimSpace(name)
		if !have[name] {
			t.Errorf("AGENTS.md lists help topic %q, which doesn't exist", name)
		}
	}
}

func TestVersionString(t *testing.T) {
	noInfo := func() (*debug.BuildInfo, bool) { return nil, false }
	info := func(v string, settings ...string) func() (*debug.BuildInfo, bool) {
		bi := &debug.BuildInfo{Main: debug.Module{Version: v}}
		for i := 0; i+1 < len(settings); i += 2 {
			bi.Settings = append(bi.Settings, debug.BuildSetting{Key: settings[i], Value: settings[i+1]})
		}
		return func() (*debug.BuildInfo, bool) { return bi, true }
	}
	for _, tc := range []struct {
		name, ldflags string
		info          func() (*debug.BuildInfo, bool)
		want          string
	}{
		{"ldflags win", "v1.0.0-3-gabc", info("v0.9.0"), "rnav v1.0.0-3-gabc"},
		{"module version", "", info("v1.0.0"), "rnav v1.0.0"},
		{"vcs dirty", "", info("(devel)", "vcs.revision", "0123456789abcdef0123", "vcs.modified", "true"), "rnav devel 0123456789ab-dirty"},
		{"vcs clean", "", info("(devel)", "vcs.revision", "abc", "vcs.modified", "false"), "rnav devel abc"},
		{"bare devel", "", info("(devel)"), "rnav (devel, unknown revision)"},
		{"no build info", "", noInfo, "rnav (unknown version)"},
	} {
		if got := versionString(tc.ldflags, tc.info); got != tc.want {
			t.Errorf("%s: %q, want %q", tc.name, got, tc.want)
		}
	}
}

// The installed cheatsheet (AGENTS.md, embedded) covers the whole agent-facing
// surface: every read and edit command, plus verify.
func TestCheatsheetCoversSurface(t *testing.T) {
	for _, cmd := range cmdspec.Registry {
		if cmd.Category == cmdspec.CategoryMeta && cmd.Name != "verify" {
			continue // install and version are for people, not agents
		}
		if !strings.Contains(agentDoc, "rnav "+cmd.Name) {
			t.Errorf("AGENTS.md never shows `rnav %s`", cmd.Name)
		}
	}
	for _, intent := range []string{"rename", "replace", "insert", "drop", "set", "create"} {
		if !strings.Contains(agentDoc, "commit "+intent) && !strings.Contains(agentDoc, "commit\n  "+intent) {
			t.Errorf("AGENTS.md never shows `commit %s`", intent)
		}
	}
}

// `rnav help <command>` lists every flag the command's registry entry has
// (the list dispatch's flag table is tested against), for every command.
func TestCommandHelpListsFlags(t *testing.T) {
	for i := range cmdspec.Registry {
		cmd := &cmdspec.Registry[i]
		var b strings.Builder
		printCommandHelp(&b, cmd)
		out := b.String()
		if !strings.HasPrefix(out, "rnav "+cmd.Name) {
			t.Errorf("%s: help starts %q", cmd.Name, out)
		}
		for _, f := range cmd.Flags {
			if !strings.Contains(out, "--"+f.Name) {
				t.Errorf("rnav help %s doesn't list --%s", cmd.Name, f.Name)
			}
		}
	}
}
