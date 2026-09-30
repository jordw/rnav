package structedit

import (
	"errors"
	"strings"
	"testing"
)

type setCase struct {
	name string
	src  string
	op   Op
	want string
}

func runCases(t *testing.T, f Format, cases []setCase) {
	t.Helper()
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			r, err := Set([]byte(c.src), f, c.op)
			if err != nil {
				t.Fatalf("Set: %v", err)
			}
			got := string(r.Apply([]byte(c.src)))
			if got != c.want {
				t.Fatalf("got:\n%s\nwant:\n%s", got, c.want)
			}
			// The splice is the only change: bytes before Start and after End
			// are the original's, byte-for-byte.
			if got[:r.Start] != c.src[:r.Start] || got[r.Start+len(r.Text):] != c.src[r.End:] {
				t.Fatalf("bytes outside the splice changed")
			}
			// JSON results must still parse.
			if f == JSON {
				if _, err := parse([]byte(got), JSON); err != nil {
					t.Fatalf("result does not parse: %v\n%s", err, got)
				}
			} else if _, err := parse([]byte(got), YAML); err != nil {
				t.Fatalf("result does not parse: %v\n%s", err, got)
			}
		})
	}
}

const cf = `{
    "ETag": "E2QWRUHAPOMQZL",
    "DistributionConfig": {
        "Comment": "site \"prod\"",
        "HttpVersion": "http2",
        "Enabled":true,
        "Origins": {
            "Quantity": 1,
            "Items": [
                { "Id": "s3-origin", "DomainName": "a.s3.amazonaws.com" },
                { "Id": "api", "DomainName": "api.example.com" }
            ]
        },
        "Aliases": {"Quantity": 0}
    }
}
`

func TestSetJSON(t *testing.T) {
	runCases(t, JSON, []setCase{
		{"nested string", cf, Op{Path: "DistributionConfig.HttpVersion", Value: "http2and3"},
			strings.Replace(cf, `"http2"`, `"http2and3"`, 1)},
		{"bool keeps tight spacing", cf, Op{Path: "DistributionConfig.Enabled", Value: "false"},
			strings.Replace(cf, `"Enabled":true`, `"Enabled":false`, 1)},
		{"array index", cf, Op{Path: "DistributionConfig.Origins.Items[1].DomainName", Value: "b.example.com"},
			strings.Replace(cf, `"api.example.com"`, `"b.example.com"`, 1)},
		{"named array item by Id", cf, Op{Path: "DistributionConfig.Origins.Items[api].DomainName", Value: "c.example.com"},
			strings.Replace(cf, `"api.example.com"`, `"c.example.com"`, 1)},
		{"number", cf, Op{Path: "DistributionConfig.Origins.Quantity", Value: "2"},
			strings.Replace(cf, `"Quantity": 1`, `"Quantity": 2`, 1)},
		{"string escaping", cf, Op{Path: "DistributionConfig.Comment", Value: `say "hi" \ bye`},
			strings.Replace(cf, `"site \"prod\""`, `"say \"hi\" \\ bye"`, 1)},
		{"forced string", cf, Op{Path: "DistributionConfig.Origins.Quantity", Value: "2", String: true},
			strings.Replace(cf, `"Quantity": 1`, `"Quantity": "2"`, 1)},
		{"flow literal re-encoded", cf, Op{Path: "DistributionConfig.Aliases.Items", Value: "[a.com, b.com]"},
			strings.Replace(cf, `{"Quantity": 0}`, `{"Quantity": 0, "Items": ["a.com", "b.com"]}`, 1)},
		{"insert into multi-line object at sibling indent", cf, Op{Path: "DistributionConfig.IsIPV6Enabled", Value: "true"},
			strings.Replace(cf, "\"Aliases\": {\"Quantity\": 0}\n", "\"Aliases\": {\"Quantity\": 0},\n        \"IsIPV6Enabled\": true\n", 1)},
		{"insert with missing intermediates", `{
  "a": 1
}
`, Op{Path: "b.c", Value: "x", Create: true}, `{
  "a": 1,
  "b": {
    "c": "x"
  }
}
`},
		{"insert into empty object", "{\n  \"a\": {}\n}\n", Op{Path: "a.k", Value: "1"},
			"{\n  \"a\": {\n    \"k\": 1\n  }\n}\n"},
		{"quoted key with dot", `{"a.b": {"c d": 1}}`, Op{Path: `"a.b"["c d"]`, Value: "2"}, `{"a.b": {"c d": 2}}`},
		{"quoted key, dotted form", `{"a.b": {"c": 1}}`, Op{Path: `'a.b'.c`, Value: "3"}, `{"a.b": {"c": 3}}`},
		{"valid JSON kept verbatim", `{"a": 1}`, Op{Path: "a", Value: `{"x":1,  "y":[2]}`}, `{"a": {"x":1,  "y":[2]}}`},
		{"root array", `[1, 2, 3]`, Op{Path: "[2]", Value: "9"}, `[1, 2, 9]`},
		{"jsonc comments survive", "{\n  // the version\n  \"v\": 1, /* inline */\n  \"w\": 2,\n}\n",
			Op{Path: "w", Value: "3"}, "{\n  // the version\n  \"v\": 1, /* inline */\n  \"w\": 3,\n}\n"},
		{"multi-line value reindented", "{\n  \"a\": 1\n}\n", Op{Path: "a", Value: "[\n  1,\n  2\n]"},
			"{\n  \"a\": [\n    1,\n    2\n  ]\n}\n"},
		{"insert into minified object", `{"a":1}`, Op{Path: "b", Value: "x"}, `{"a":1,"b":"x"}`},
		{"insert into single-line object", `{"a": 1, "b": 2}`, Op{Path: "c", Value: "3"}, `{"a": 1, "b": 2, "c": 3}`},
		{"delete middle key", `{"a": 1, "b": 2, "c": 3}`, Op{Path: "b", Delete: true}, `{"a": 1, "c": 3}`},
		{"delete last key", "{\n  \"a\": 1,\n  \"b\": 2\n}\n", Op{Path: "b", Delete: true}, "{\n  \"a\": 1\n}\n"},
		{"delete only key", `{"a": {"b": 1}}`, Op{Path: "a.b", Delete: true}, `{"a": {}}`},
		{"delete array item", `[1, 2, 3]`, Op{Path: "[0]", Delete: true}, `[2, 3]`},
	})
}

const workflow = `# deploy workflow
name: Deploy
on:
  push:
    branches: [main]   # release branch
  workflow_dispatch:
env:
  NODE_VERSION: '18'
  REGION: us-east-1
jobs:
  deploy:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Build
        run: make build
      # rollout check
      - name: Verify rollout
        run: |
          kubectl rollout status deploy/web
          echo done
        timeout-minutes: 5
    needs:
      - test
      - lint
`

func TestSetYAML(t *testing.T) {
	runCases(t, YAML, []setCase{
		{"flow list keeps comment", workflow, Op{Path: "on.push.branches", Value: "[master]"},
			strings.Replace(workflow, "[main]   # release", "[master]   # release", 1)},
		{"flow list item", workflow, Op{Path: "on.push.branches[0]", Value: "trunk"},
			strings.Replace(workflow, "[main]", "[trunk]", 1)},
		{"scalar", workflow, Op{Path: "jobs.deploy.runs-on", Value: "ubuntu-24.04"},
			strings.Replace(workflow, "ubuntu-latest", "ubuntu-24.04", 1)},
		{"quoted scalar keeps its quotes", workflow, Op{Path: "env.NODE_VERSION", Value: "20", String: true},
			strings.Replace(workflow, "'18'", "'20'", 1)},
		{"named list item", workflow, Op{Path: "jobs.deploy.steps[Build].run", Value: "make all"},
			strings.Replace(workflow, "run: make build", "run: make all", 1)},
		{"named list item, quoted label", workflow, Op{Path: `jobs.deploy.steps["Verify rollout"].timeout-minutes`, Value: "10"},
			strings.Replace(workflow, "timeout-minutes: 5", "timeout-minutes: 10", 1)},
		{"index into block list", workflow, Op{Path: "jobs.deploy.steps[0].uses", Value: "actions/checkout@v5"},
			strings.Replace(workflow, "checkout@v4", "checkout@v5", 1)},
		{"block list replaced by flow", workflow, Op{Path: "jobs.deploy.needs", Value: "[test]"},
			strings.Replace(workflow, "needs:\n      - test\n      - lint\n", "needs: [test]\n", 1)},
		{"block scalar replaced", workflow, Op{Path: "jobs.deploy.steps[Verify rollout].run", Value: "make verify"},
			strings.Replace(workflow, "|\n          kubectl rollout status deploy/web\n          echo done", "make verify", 1)},
		{"null value set", workflow, Op{Path: "on.workflow_dispatch", Value: "{}"},
			strings.Replace(workflow, "workflow_dispatch:", "workflow_dispatch: {}", 1)},
		{"insert key into null map", workflow, Op{Path: "on.workflow_dispatch.inputs", Value: "{}"},
			strings.Replace(workflow, "workflow_dispatch:\n", "workflow_dispatch:\n    inputs: {}\n", 1)},
		{"insert key at sibling indent", workflow, Op{Path: "env.STAGE", Value: "prod"},
			strings.Replace(workflow, "REGION: us-east-1\n", "REGION: us-east-1\n  STAGE: prod\n", 1)},
		{"insert into item map", workflow, Op{Path: "jobs.deploy.steps[Build].shell", Value: "bash"},
			strings.Replace(workflow, "run: make build\n", "run: make build\n        shell: bash\n", 1)},
		{"insert nested intermediates", workflow, Op{Path: "jobs.deploy.env.A.B", Value: "1", Create: true},
			strings.Replace(workflow, "      - lint\n", "      - lint\n    env:\n      A:\n        B: 1\n", 1)},
		{"string needing quotes", workflow, Op{Path: "name", Value: "Deploy: prod"},
			strings.Replace(workflow, "name: Deploy\n", "name: \"Deploy: prod\"\n", 1)},
		{"multi-line block value", workflow, Op{Path: "jobs.deploy.needs", Value: "- a\n- b\n"},
			strings.Replace(workflow, "needs:\n      - test\n      - lint\n", "needs:\n      - a\n      - b\n", 1)},
		{"delete key", workflow, Op{Path: "env.REGION", Delete: true},
			strings.Replace(workflow, "  REGION: us-east-1\n", "", 1)},
		{"delete named item", workflow, Op{Path: "jobs.deploy.steps[Build]", Delete: true},
			strings.Replace(workflow, "      - name: Build\n        run: make build\n", "", 1)},
		{"delete first key of item", workflow, Op{Path: "jobs.deploy.steps[Build].name", Delete: true},
			strings.Replace(workflow, "- name: Build\n        run:", "- run:", 1)},
		{"delete block list item", workflow, Op{Path: "jobs.deploy.needs[1]", Delete: true},
			strings.Replace(workflow, "      - lint\n", "", 1)},
		{"flow map", "on: {push: {branches: [a]}}\n", Op{Path: "on.push.tags", Value: "[v*]"},
			"on: {push: {branches: [a], tags: [v*]}}\n"},
		{"empty document", "", Op{Path: "a.b", Value: "1", Create: true}, "a:\n  b: 1\n"},
		{"seq at key column", "list:\n- a\n- b\nnext: 1\n", Op{Path: "next", Value: "2"}, "list:\n- a\n- b\nnext: 2\n"},
		{"document marker", "---\na: 1 # one\n", Op{Path: "a", Value: "2"}, "---\na: 2 # one\n"},
		{"crlf", "a: 1\r\nb: 2\r\n", Op{Path: "b", Value: "3"}, "a: 1\r\nb: 3\r\n"},
		{"value on the next line", "a:\n  old value\nb: 1\n", Op{Path: "a", Value: "new"}, "a:\n  new\nb: 1\n"},
		{"anchor on a block value kept", "default: &default\n  adapter: pg\ndev:\n  <<: *default\n",
			Op{Path: "default", Value: "{}"}, "default: &default {}\ndev:\n  <<: *default\n"},
		{"wrapped plain scalar replaced whole", "steps:\n  - apt-get install -y a\n    b c\n  - make\n",
			Op{Path: "steps[0]", Value: "true"}, "steps:\n  - true\n  - make\n"},
		{"block list with wrapped last item", "s:\n  - a\n  - b\n    c\nn: 1\n",
			Op{Path: "s", Value: "[x]"}, "s: [x]\nn: 1\n"},
		{"anchor kept", "base: &b\n  x: 1\nother: *b\n", Op{Path: "base.x", Value: "2"}, "base: &b\n  x: 2\nother: *b\n"},
	})
}

func TestSetNotFound(t *testing.T) {
	_, err := Set([]byte(cf), JSON, Op{Path: "DistributionConfig.Origins.Nope.X", Value: "1"})
	var nf *NotFoundError
	if !errors.As(err, &nf) {
		t.Fatalf("want NotFoundError, got %v", err)
	}
	if nf.Matched != "DistributionConfig.Origins" || !strings.Contains(nf.Detail, "Quantity, Items") ||
		!strings.Contains(nf.Detail, "--create") {
		t.Fatalf("unexpected: %+v", nf)
	}
	_, err = Set([]byte(workflow), YAML, Op{Path: "jobs.deploy.steps[Deploy].run", Value: "x"})
	if !errors.As(err, &nf) || !strings.Contains(nf.Detail, "[2] Verify rollout") {
		t.Fatalf("want item listing, got %v", err)
	}
	_, err = Set([]byte(workflow), YAML, Op{Path: "jobs.deploy.steps[9]", Value: "x"})
	if !errors.As(err, &nf) || !strings.Contains(nf.Detail, "[0]-[2]") {
		t.Fatalf("want bounds, got %v", err)
	}
	_, err = Set([]byte(workflow), YAML, Op{Path: "env.REGION.x", Value: "x"})
	if !errors.As(err, &nf) || !strings.Contains(nf.Detail, "is a scalar") {
		t.Fatalf("want scalar error, got %v", err)
	}
	if _, err := Set([]byte(workflow), YAML, Op{Path: "env.MISSING", Delete: true}); !errors.As(err, &nf) {
		t.Fatalf("delete of a missing key must fail, got %v", err)
	}
}

func TestParsePath(t *testing.T) {
	for in, want := range map[string]string{
		"a.b[0].c":                "a.b[0].c",
		`a."b.c".d`:               `a."b.c".d`,
		`a["b.c"]`:                `a[b.c]`,
		"steps[Verify rollout]":   "steps[Verify rollout]",
		`steps["Verify rollout"]`: "steps[Verify rollout]",
		"[1][2]":                  "[1][2]",
		".a":                      "a",
	} {
		segs, err := parsePath(in)
		if err != nil {
			t.Fatalf("%s: %v", in, err)
		}
		if got := formatPath(segs); got != want {
			t.Errorf("%s: got %s want %s", in, got, want)
		}
	}
	for _, bad := range []string{"", "a..b", "a[", "a[]", `a."b`} {
		if _, err := parsePath(bad); err == nil {
			t.Errorf("%q: want error", bad)
		}
	}
}
