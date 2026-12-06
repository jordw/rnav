//! Port of internal/codeindex/ondemand/parse_yaml_test.go: YAML parser raw results.
mod bsupport;
use bsupport::s;
use parsers::yaml::parse_yaml;

/// yamlOutline: parse_yaml's symbols one per line as "type name start-end".
fn yaml_outline(src: &str) -> String {
    let mut b = String::new();
    for x in parse_yaml(src.as_bytes()) {
        b += &format!("{} {} {}-{}\n", x.typ, s(&x.name), x.start_line, x.end_line);
    }
    b
}

fn assert_outline(got: &str, want: &str) {
    assert_eq!(got, want.trim_start_matches('\n'), "outline mismatch");
}

#[test]
fn parse_yaml_workflow() {
    let src = r#"name: Deploy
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
"#;
    assert_outline(
        &yaml_outline(src),
        "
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
",
    );
}

#[test]
fn parse_yaml_multi_document_dedup() {
    let src = "apiVersion: v1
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
";
    assert_outline(
        &yaml_outline(src),
        "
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
",
    );
}

#[test]
fn parse_yaml_flow_and_quoted_spanning_lines() {
    let src = r#"matrix: [
  "a: not a key",
  b,
]
message: "first line
  second: not a key"
tags: {x: 1, y: 2}
after: 1
"#;
    assert_outline(
        &yaml_outline(src),
        "
key matrix 1-4
key message 5-6
key tags 7-7
key after 8-8
",
    );
}

#[test]
fn parse_yaml_top_level_sequence() {
    // An Ansible playbook: named items at the top, keys inside them, and a
    // nested list of named tasks. The labelling name: key is not repeated as
    // its own symbol; an unnamed item (and everything under it) is skipped.
    let src = "- name: Web servers
  hosts: web
  tasks:
    - name: Install nginx
      apt: {name: nginx}
- hosts: db
  vars:
    port: 5432
";
    assert_outline(
        &yaml_outline(src),
        "
item [Web servers] 1-5
key [Web servers].hosts 2-2
key [Web servers].tasks 3-5
item [Web servers].tasks[Install nginx] 4-5
",
    );
}

#[test]
fn parse_yaml_edge_syntax() {
    let src = concat!(
        "\"quoted key\": 1\r\n",
        "'single': 2\r\n",
        "base: &defaults\r\n",
        "  adapter: pg\r\n",
        "dev:\r\n",
        "  <<: *defaults\r\n",
        "  url: http://localhost:5432\r\n",
        "script: !!str |\r\n",
        "  - name: not an item\r\n",
        "\r\n",
        "  still: scalar\r\n",
        "end: yes\r\n",
    );
    assert_outline(
        &yaml_outline(src),
        "
key quoted key 1-1
key single 2-2
key base 3-4
key base.adapter 4-4
key dev 5-7
key dev.<< 6-6
key dev.url 7-7
key script 8-11
key end 12-12
",
    );
}

#[test]
fn parse_yaml_depth_bound() {
    let src = "a:
  b:
    c:
      d: too deep
";
    assert_outline(&yaml_outline(src), "\nkey a 1-4\nkey a.b 2-4\nkey a.b.c 3-4\n");
}

#[test]
fn parse_yaml_no_panic_on_junk() {
    for src in [
        "",
        "-",
        "- ",
        "---",
        ":",
        ": x",
        "- - - a: b",
        "key: [",
        "key: \"",
        "key: '",
        "? complex\n: value",
        "|\n  x",
        "\t\tkey: v",
        "a:\n\t- b",
        "{a: 1}",
        "- |\n",
    ] {
        let _ = parse_yaml(src.as_bytes());
        let _ = parsers::parse("x.yml", src.as_bytes());
    }
}
