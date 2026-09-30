package main

import (
	"strings"
	"testing"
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
