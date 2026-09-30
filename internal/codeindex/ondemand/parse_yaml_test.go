package ondemand

import (
	"fmt"
	"strings"
	"testing"
)

// yamlOutline renders ParseYAML's symbols one per line as
// "type name start-end", the shape the assertions below compare against.
func yamlOutline(src string) string {
	var b strings.Builder
	for _, s := range ParseYAML([]byte(src)) {
		fmt.Fprintf(&b, "%s %s %d-%d\n", s.Type, s.Name, s.StartLine, s.EndLine)
	}
	return b.String()
}

func assertOutline(t *testing.T, got, want string) {
	t.Helper()
	want = strings.TrimLeft(want, "\n")
	if got != want {
		t.Errorf("outline mismatch\n--- got\n%s--- want\n%s", got, want)
	}
}

func TestParseYAML_Workflow(t *testing.T) {
	src := `name: Deploy
# a comment line is not a key
on:
  push:
    branches: [main]
  workflow_dispatch:

jobs:
  build:
    runs-on: ubuntu-latest   # trailing comment
    steps:
      - uses: actions/checkout@v4
      - name: Build image
        run: |
          docker build .
          fake: key inside a block scalar
      - name: "Push image"
        run: docker push app
  deploy:
    needs: build
    steps:
    - name: Verify rollout
      run: >
        kubectl rollout status
        notakey: either
    - id: notify
      with:
        payload: '{"a": 1}'
`
	assertOutline(t, yamlOutline(src), `
key name 1-1
key on 3-6
key on.push 4-5
key on.push.branches 5-5
key on.workflow_dispatch 6-6
key jobs 8-28
key jobs.build 9-18
key jobs.build.runs-on 10-10
key jobs.build.steps 11-18
item jobs.build.steps[Build image] 13-16
item jobs.build.steps[Push image] 17-18
key jobs.deploy 19-28
key jobs.deploy.needs 20-20
key jobs.deploy.steps 21-28
item jobs.deploy.steps[Verify rollout] 22-25
item jobs.deploy.steps[notify] 26-28
`)
}

func TestParseYAML_MultiDocumentDedup(t *testing.T) {
	src := `apiVersion: v1
kind: Service
metadata:
  name: web
---
apiVersion: apps/v1
kind: Deployment
metadata:
  name: web
spec:
  template:
    spec:
      containers:
        - name: app
          image: app:1
...
`
	assertOutline(t, yamlOutline(src), `
key apiVersion 1-1
key kind 2-2
key metadata 3-4
key metadata.name 4-4
key apiVersion#2 6-6
key kind#2 7-7
key metadata#2 8-9
key metadata#2.name 9-9
key spec 10-15
key spec.template 11-15
key spec.template.spec 12-15
`)
}

func TestParseYAML_FlowAndQuotedSpanningLines(t *testing.T) {
	src := `matrix: [
  "a: not a key",
  b,
]
message: "first line
  second: not a key"
tags: {x: 1, y: 2}
after: 1
`
	assertOutline(t, yamlOutline(src), `
key matrix 1-4
key message 5-6
key tags 7-7
key after 8-8
`)
}

func TestParseYAML_TopLevelSequence(t *testing.T) {
	// An Ansible playbook: named items at the top, keys inside them, and a
	// nested list of named tasks. The labelling name: key is not repeated as
	// its own symbol; an unnamed item (and everything under it) is skipped.
	src := `- name: Web servers
  hosts: web
  tasks:
    - name: Install nginx
      apt: {name: nginx}
- hosts: db
  vars:
    port: 5432
`
	assertOutline(t, yamlOutline(src), `
item [Web servers] 1-5
key [Web servers].hosts 2-2
key [Web servers].tasks 3-5
item [Web servers].tasks[Install nginx] 4-5
`)
}

func TestParseYAML_EdgeSyntax(t *testing.T) {
	src := "\"quoted key\": 1\r\n" +
		"'single': 2\r\n" +
		"base: &defaults\r\n" +
		"  adapter: pg\r\n" +
		"dev:\r\n" +
		"  <<: *defaults\r\n" +
		"  url: http://localhost:5432\r\n" +
		"script: !!str |\r\n" +
		"  - name: not an item\r\n" +
		"\r\n" +
		"  still: scalar\r\n" +
		"end: yes\r\n"
	assertOutline(t, yamlOutline(src), `
key quoted key 1-1
key single 2-2
key base 3-4
key base.adapter 4-4
key dev 5-7
key dev.<< 6-6
key dev.url 7-7
key script 8-11
key end 12-12
`)
}

func TestParseYAML_DepthBound(t *testing.T) {
	src := `a:
  b:
    c:
      d: too deep
`
	assertOutline(t, yamlOutline(src), `
key a 1-4
key a.b 2-4
key a.b.c 3-4
`)
}

func TestParseYAML_NoPanicOnJunk(t *testing.T) {
	for _, src := range []string{
		"", "-", "- ", "---", ":", ": x", "- - - a: b", "key: [", "key: \"", "key: '",
		"? complex\n: value", "|\n  x", "\t\tkey: v", "a:\n\t- b", "{a: 1}", "- |\n",
	} {
		_ = ParseYAML([]byte(src))
		_ = Parse("x.yml", []byte(src))
	}
}
