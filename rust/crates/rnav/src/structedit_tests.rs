//! internal/structedit's tests (set_test.go, set_fuzz_test.go), ported: every
//! TestSetJSON/TestSetYAML case with its splice-only and still-parses checks,
//! TestSetNotFound, TestParsePath, and FuzzSet's properties over its seeds and
//! seeded random mutations of them (a fixed-seed loop instead of Go's fuzzer).
use super::*;

fn op(path: &str, value: &str) -> Op {
    Op { path: path.into(), value: value.into(), string: false, delete: false, create: false }
}
fn op_string(path: &str, value: &str) -> Op {
    Op { string: true, ..op(path, value) }
}
fn op_create(path: &str, value: &str) -> Op {
    Op { create: true, ..op(path, value) }
}
fn op_delete(path: &str) -> Op {
    Op { delete: true, ..op(path, "") }
}

/// runCases: Set, Apply, the bytes outside the splice unchanged, the result
/// still parses in its format.
fn run_cases(f: Format, cases: &[(&str, &str, Op, String)]) {
    for (name, src, op, want) in cases {
        let r = match set(src.as_bytes(), f, op) {
            Ok(r) => r,
            Err(e) => panic!("{name}: Set: {}", String::from_utf8_lossy(&e.text())),
        };
        let got = r.apply(src.as_bytes());
        assert_eq!(String::from_utf8_lossy(&got), *want, "{name}");
        assert_eq!(&got[..r.start], &src.as_bytes()[..r.start], "{name}: bytes before the splice changed");
        assert_eq!(&got[r.start + r.text.len()..], &src.as_bytes()[r.end..], "{name}: bytes after the splice changed");
        if let Err(e) = parse(&got, f) {
            panic!("{name}: result does not parse: {}\n{}", String::from_utf8_lossy(&e.text()), want);
        }
    }
}

const CF: &str = r#"{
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
"#;

fn rep(s: &str, from: &str, to: &str) -> String {
    assert!(s.contains(from), "test fixture lacks {from:?}");
    s.replacen(from, to, 1)
}

#[test]
fn set_json() {
    let s = |x: &str| x.to_string();
    run_cases(
        Format::Json,
        &[
            (
                "nested string",
                CF,
                op("DistributionConfig.HttpVersion", "http2and3"),
                rep(CF, r#""http2""#, r#""http2and3""#),
            ),
            (
                "bool keeps tight spacing",
                CF,
                op("DistributionConfig.Enabled", "false"),
                rep(CF, r#""Enabled":true"#, r#""Enabled":false"#),
            ),
            (
                "array index",
                CF,
                op("DistributionConfig.Origins.Items[1].DomainName", "b.example.com"),
                rep(CF, r#""api.example.com""#, r#""b.example.com""#),
            ),
            (
                "named array item by Id",
                CF,
                op("DistributionConfig.Origins.Items[api].DomainName", "c.example.com"),
                rep(CF, r#""api.example.com""#, r#""c.example.com""#),
            ),
            (
                "number",
                CF,
                op("DistributionConfig.Origins.Quantity", "2"),
                rep(CF, r#""Quantity": 1"#, r#""Quantity": 2"#),
            ),
            (
                "string escaping",
                CF,
                op("DistributionConfig.Comment", r#"say "hi" \ bye"#),
                rep(CF, r#""site \"prod\"""#, r#""say \"hi\" \\ bye""#),
            ),
            (
                "forced string",
                CF,
                op_string("DistributionConfig.Origins.Quantity", "2"),
                rep(CF, r#""Quantity": 1"#, r#""Quantity": "2""#),
            ),
            (
                "flow literal re-encoded",
                CF,
                op("DistributionConfig.Aliases.Items", "[a.com, b.com]"),
                rep(CF, r#"{"Quantity": 0}"#, r#"{"Quantity": 0, "Items": ["a.com", "b.com"]}"#),
            ),
            (
                "insert into multi-line object at sibling indent",
                CF,
                op("DistributionConfig.IsIPV6Enabled", "true"),
                rep(
                    CF,
                    "\"Aliases\": {\"Quantity\": 0}\n",
                    "\"Aliases\": {\"Quantity\": 0},\n        \"IsIPV6Enabled\": true\n",
                ),
            ),
            (
                "insert with missing intermediates",
                "{\n  \"a\": 1\n}\n",
                op_create("b.c", "x"),
                s("{\n  \"a\": 1,\n  \"b\": {\n    \"c\": \"x\"\n  }\n}\n"),
            ),
            (
                "insert into empty object",
                "{\n  \"a\": {}\n}\n",
                op("a.k", "1"),
                s("{\n  \"a\": {\n    \"k\": 1\n  }\n}\n"),
            ),
            ("quoted key with dot", r#"{"a.b": {"c d": 1}}"#, op(r#""a.b"["c d"]"#, "2"), s(r#"{"a.b": {"c d": 2}}"#)),
            ("quoted key, dotted form", r#"{"a.b": {"c": 1}}"#, op("'a.b'.c", "3"), s(r#"{"a.b": {"c": 3}}"#)),
            (
                "valid JSON kept verbatim",
                r#"{"a": 1}"#,
                op("a", r#"{"x":1,  "y":[2]}"#),
                s(r#"{"a": {"x":1,  "y":[2]}}"#),
            ),
            ("root array", "[1, 2, 3]", op("[2]", "9"), s("[1, 2, 9]")),
            (
                "jsonc comments survive",
                "{\n  // the version\n  \"v\": 1, /* inline */\n  \"w\": 2,\n}\n",
                op("w", "3"),
                s("{\n  // the version\n  \"v\": 1, /* inline */\n  \"w\": 3,\n}\n"),
            ),
            (
                "multi-line value reindented",
                "{\n  \"a\": 1\n}\n",
                op("a", "[\n  1,\n  2\n]"),
                s("{\n  \"a\": [\n    1,\n    2\n  ]\n}\n"),
            ),
            ("insert into minified object", r#"{"a":1}"#, op("b", "x"), s(r#"{"a":1,"b":"x"}"#)),
            ("insert into single-line object", r#"{"a": 1, "b": 2}"#, op("c", "3"), s(r#"{"a": 1, "b": 2, "c": 3}"#)),
            ("delete middle key", r#"{"a": 1, "b": 2, "c": 3}"#, op_delete("b"), s(r#"{"a": 1, "c": 3}"#)),
            ("delete last key", "{\n  \"a\": 1,\n  \"b\": 2\n}\n", op_delete("b"), s("{\n  \"a\": 1\n}\n")),
            ("delete only key", r#"{"a": {"b": 1}}"#, op_delete("a.b"), s(r#"{"a": {}}"#)),
            ("delete array item", "[1, 2, 3]", op_delete("[0]"), s("[2, 3]")),
        ],
    );
}

const WORKFLOW: &str = "# deploy workflow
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
";

#[test]
fn set_yaml() {
    let w = WORKFLOW;
    let s = |x: &str| x.to_string();
    run_cases(
        Format::Yaml,
        &[
            (
                "flow list keeps comment",
                w,
                op("on.push.branches", "[master]"),
                rep(w, "[main]   # release", "[master]   # release"),
            ),
            ("flow list item", w, op("on.push.branches[0]", "trunk"), rep(w, "[main]", "[trunk]")),
            ("scalar", w, op("jobs.deploy.runs-on", "ubuntu-24.04"), rep(w, "ubuntu-latest", "ubuntu-24.04")),
            ("quoted scalar keeps its quotes", w, op_string("env.NODE_VERSION", "20"), rep(w, "'18'", "'20'")),
            (
                "named list item",
                w,
                op("jobs.deploy.steps[Build].run", "make all"),
                rep(w, "run: make build", "run: make all"),
            ),
            (
                "named list item, quoted label",
                w,
                op(r#"jobs.deploy.steps["Verify rollout"].timeout-minutes"#, "10"),
                rep(w, "timeout-minutes: 5", "timeout-minutes: 10"),
            ),
            (
                "index into block list",
                w,
                op("jobs.deploy.steps[0].uses", "actions/checkout@v5"),
                rep(w, "checkout@v4", "checkout@v5"),
            ),
            (
                "block list replaced by flow",
                w,
                op("jobs.deploy.needs", "[test]"),
                rep(w, "needs:\n      - test\n      - lint\n", "needs: [test]\n"),
            ),
            (
                "block scalar replaced",
                w,
                op("jobs.deploy.steps[Verify rollout].run", "make verify"),
                rep(w, "|\n          kubectl rollout status deploy/web\n          echo done", "make verify"),
            ),
            (
                "null value set",
                w,
                op("on.workflow_dispatch", "{}"),
                rep(w, "workflow_dispatch:", "workflow_dispatch: {}"),
            ),
            (
                "insert key into null map",
                w,
                op("on.workflow_dispatch.inputs", "{}"),
                rep(w, "workflow_dispatch:\n", "workflow_dispatch:\n    inputs: {}\n"),
            ),
            (
                "insert key at sibling indent",
                w,
                op("env.STAGE", "prod"),
                rep(w, "REGION: us-east-1\n", "REGION: us-east-1\n  STAGE: prod\n"),
            ),
            (
                "insert into item map",
                w,
                op("jobs.deploy.steps[Build].shell", "bash"),
                rep(w, "run: make build\n", "run: make build\n        shell: bash\n"),
            ),
            (
                "insert nested intermediates",
                w,
                op_create("jobs.deploy.env.A.B", "1"),
                rep(w, "      - lint\n", "      - lint\n    env:\n      A:\n        B: 1\n"),
            ),
            (
                "string needing quotes",
                w,
                op("name", "Deploy: prod"),
                rep(w, "name: Deploy\n", "name: \"Deploy: prod\"\n"),
            ),
            (
                "multi-line block value",
                w,
                op("jobs.deploy.needs", "- a\n- b\n"),
                rep(w, "needs:\n      - test\n      - lint\n", "needs:\n      - a\n      - b\n"),
            ),
            ("delete key", w, op_delete("env.REGION"), rep(w, "  REGION: us-east-1\n", "")),
            (
                "delete named item",
                w,
                op_delete("jobs.deploy.steps[Build]"),
                rep(w, "      - name: Build\n        run: make build\n", ""),
            ),
            (
                "delete first key of item",
                w,
                op_delete("jobs.deploy.steps[Build].name"),
                rep(w, "- name: Build\n        run:", "- run:"),
            ),
            ("delete block list item", w, op_delete("jobs.deploy.needs[1]"), rep(w, "      - lint\n", "")),
            (
                "flow map",
                "on: {push: {branches: [a]}}\n",
                op("on.push.tags", "[v*]"),
                s("on: {push: {branches: [a], tags: [v*]}}\n"),
            ),
            ("empty document", "", op_create("a.b", "1"), s("a:\n  b: 1\n")),
            ("seq at key column", "list:\n- a\n- b\nnext: 1\n", op("next", "2"), s("list:\n- a\n- b\nnext: 2\n")),
            ("document marker", "---\na: 1 # one\n", op("a", "2"), s("---\na: 2 # one\n")),
            ("crlf", "a: 1\r\nb: 2\r\n", op("b", "3"), s("a: 1\r\nb: 3\r\n")),
            ("value on the next line", "a:\n  old value\nb: 1\n", op("a", "new"), s("a:\n  new\nb: 1\n")),
            (
                "anchor on a block value kept",
                "default: &default\n  adapter: pg\ndev:\n  <<: *default\n",
                op("default", "{}"),
                s("default: &default {}\ndev:\n  <<: *default\n"),
            ),
            (
                "wrapped plain scalar replaced whole",
                "steps:\n  - apt-get install -y a\n    b c\n  - make\n",
                op("steps[0]", "true"),
                s("steps:\n  - true\n  - make\n"),
            ),
            (
                "block list with wrapped last item",
                "s:\n  - a\n  - b\n    c\nn: 1\n",
                op("s", "[x]"),
                s("s: [x]\nn: 1\n"),
            ),
            ("anchor kept", "base: &b\n  x: 1\nother: *b\n", op("base.x", "2"), s("base: &b\n  x: 2\nother: *b\n")),
        ],
    );
}

fn not_found(src: &str, f: Format, op: Op) -> NotFound {
    match set(src.as_bytes(), f, &op) {
        Err(SetError::NotFound(nf)) => nf,
        Err(e) => panic!("want NotFound, got {}", String::from_utf8_lossy(&e.text())),
        Ok(_) => panic!("want NotFound, got a result"),
    }
}

#[test]
fn set_not_found() {
    let s = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let nf = not_found(CF, Format::Json, op("DistributionConfig.Origins.Nope.X", "1"));
    assert_eq!(s(&nf.matched), "DistributionConfig.Origins");
    assert!(s(&nf.detail).contains("Quantity, Items") && s(&nf.detail).contains("--create"), "{}", s(&nf.detail));
    let nf = not_found(WORKFLOW, Format::Yaml, op("jobs.deploy.steps[Deploy].run", "x"));
    assert!(s(&nf.detail).contains("[2] Verify rollout"), "item listing: {}", s(&nf.detail));
    let nf = not_found(WORKFLOW, Format::Yaml, op("jobs.deploy.steps[9]", "x"));
    assert!(s(&nf.detail).contains("[0]-[2]"), "bounds: {}", s(&nf.detail));
    let nf = not_found(WORKFLOW, Format::Yaml, op("env.REGION.x", "x"));
    assert!(s(&nf.detail).contains("is a scalar"), "scalar: {}", s(&nf.detail));
    not_found(WORKFLOW, Format::Yaml, op_delete("env.MISSING"));
}

#[test]
fn parse_path_round_trip() {
    for (input, want) in [
        ("a.b[0].c", "a.b[0].c"),
        (r#"a."b.c".d"#, r#"a."b.c".d"#),
        (r#"a["b.c"]"#, "a[b.c]"),
        ("steps[Verify rollout]", "steps[Verify rollout]"),
        (r#"steps["Verify rollout"]"#, "steps[Verify rollout]"),
        ("[1][2]", "[1][2]"),
        (".a", "a"),
    ] {
        let segs =
            parse_path(input.as_bytes()).unwrap_or_else(|e| panic!("{input}: {}", String::from_utf8_lossy(&e.text())));
        assert_eq!(String::from_utf8_lossy(&format_path(&segs)), want, "{input}");
    }
    for bad in ["", "a..b", "a[", "a[]", r#"a."b"#] {
        assert!(parse_path(bad.as_bytes()).is_err(), "{bad:?}: want an error");
    }
}

// ------------------------------------------------------------ FuzzSet

/// A JSON value as encoding/json decodes it into `any` (numbers as f64,
/// objects keyed by string), with a decoder of its own so the model does not
/// share the code under test.
#[derive(Clone, Debug, PartialEq)]
enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(std::collections::BTreeMap<String, J>),
}

struct Dec<'a> {
    s: &'a [u8],
    i: usize,
    /// Set when an object repeats a key (jsonUniqueKeys).
    dup: bool,
}

impl Dec<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }
    fn lit(&mut self, w: &[u8]) -> Option<()> {
        self.s[self.i..].starts_with(w).then(|| self.i += w.len())
    }
    fn value(&mut self) -> Option<J> {
        self.ws();
        let c = *self.s.get(self.i)?;
        Some(match c {
            b'n' => self.lit(b"null").map(|_| J::Null)?,
            b't' => self.lit(b"true").map(|_| J::Bool(true))?,
            b'f' => self.lit(b"false").map(|_| J::Bool(false))?,
            b'"' => J::Str(self.string()?),
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Some(J::Arr(v));
                }
                loop {
                    v.push(self.value()?);
                    self.ws();
                    match self.s.get(self.i)? {
                        b',' => self.i += 1,
                        b']' => {
                            self.i += 1;
                            return Some(J::Arr(v));
                        }
                        _ => return None,
                    }
                }
            }
            b'{' => {
                self.i += 1;
                let mut m = std::collections::BTreeMap::new();
                self.ws();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Some(J::Obj(m));
                }
                loop {
                    self.ws();
                    if self.s.get(self.i) != Some(&b'"') {
                        return None;
                    }
                    let k = self.string()?;
                    self.ws();
                    if self.s.get(self.i) != Some(&b':') {
                        return None;
                    }
                    self.i += 1;
                    let v = self.value()?;
                    if m.insert(k, v).is_some() {
                        self.dup = true;
                    }
                    self.ws();
                    match self.s.get(self.i)? {
                        b',' => self.i += 1,
                        b'}' => {
                            self.i += 1;
                            return Some(J::Obj(m));
                        }
                        _ => return None,
                    }
                }
            }
            _ => {
                let st = self.i;
                while self.i < self.s.len() && matches!(self.s[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
                {
                    self.i += 1;
                }
                J::Num(std::str::from_utf8(&self.s[st..self.i]).ok()?.parse().ok()?)
            }
        })
    }
    fn string(&mut self) -> Option<String> {
        self.i += 1;
        let mut b: Vec<u8> = Vec::new();
        loop {
            let c = *self.s.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return Some(String::from_utf8_lossy(&b).into_owned()),
                b'\\' => {
                    let e = *self.s.get(self.i)?;
                    self.i += 1;
                    match e {
                        b'u' => {
                            let h = std::str::from_utf8(self.s.get(self.i..self.i + 4)?).ok()?;
                            let mut r = u32::from_str_radix(h, 16).ok()?;
                            self.i += 4;
                            if (0xD800..0xDC00).contains(&r) && self.s.get(self.i..self.i + 2) == Some(b"\\u") {
                                let h2 = std::str::from_utf8(self.s.get(self.i + 2..self.i + 6)?).ok()?;
                                let r2 = u32::from_str_radix(h2, 16).ok()?;
                                if (0xDC00..0xE000).contains(&r2) {
                                    r = 0x10000 + ((r - 0xD800) << 10) + (r2 - 0xDC00);
                                    self.i += 6;
                                }
                            }
                            let ch = char::from_u32(r).unwrap_or('\u{FFFD}');
                            b.extend_from_slice(ch.to_string().as_bytes());
                        }
                        b'n' => b.push(b'\n'),
                        b't' => b.push(b'\t'),
                        b'r' => b.push(b'\r'),
                        b'b' => b.push(8),
                        b'f' => b.push(12),
                        other => b.push(other),
                    }
                }
                _ => b.push(c),
            }
        }
    }
}

/// The decoded document and whether its keys are unique, or None when it is
/// not valid JSON (json_valid decides validity: it is Go's json.Valid, tested
/// on its own in structedit's tests).
fn decode(src: &[u8]) -> Option<(J, bool)> {
    if !json_valid(src) {
        return None;
    }
    let mut d = Dec { s: src, i: 0, dup: false };
    let v = d.value()?;
    Some((v, !d.dup))
}

/// modelSet.
fn model_set(doc: &mut J, keys: &[String], v: Option<J>) -> bool {
    let J::Obj(m) = doc else { return false };
    if keys.len() == 1 {
        match v {
            None => m.remove(&keys[0]).is_some(),
            Some(v) => {
                m.insert(keys[0].clone(), v);
                true
            }
        }
    } else {
        match m.get_mut(&keys[0]) {
            Some(child) => model_set(child, &keys[1..], v),
            None => false,
        }
    }
}

/// One FuzzSet input: the properties Go's fuzz target checks.
fn fuzz_set_one(src: &[u8], path: &str, value: &str, flags: u8) {
    if src.len() > 4096 || path.len() > 128 || value.len() > 256 {
        return;
    }
    let format = if flags & 1 != 0 { Format::Yaml } else { Format::Json };
    let o = Op {
        path: path.into(),
        value: value.into(),
        delete: flags & 2 != 0,
        string: flags & 4 != 0,
        create: flags & 8 != 0,
    };
    let ctx = || format!("src {:?}\npath {path:?} value {value:?} flags {flags}", String::from_utf8_lossy(src));
    let Ok(r) = set(src, format, &o) else { return };
    assert!(r.start <= r.end && r.end <= src.len(), "splice [{},{}) outside the document\n{}", r.start, r.end, ctx());
    assert_eq!(r.old, &src[r.start..r.end], "Old is not the bytes it replaces\n{}", ctx());
    let out = r.apply(src);
    assert!(
        out[..r.start] == src[..r.start] && out[r.start + r.text.len()..] == src[r.end..],
        "bytes outside the splice changed\n{}",
        ctx()
    );
    if format == Format::Json {
        assert!(
            parse(&out, format).is_ok(),
            "result no longer parses\n{}\nout {:?}",
            ctx(),
            String::from_utf8_lossy(&out)
        );
    }
    let old_s = String::from_utf8_lossy(&r.old);
    if !o.delete && !old_s.contains([':', '[', '{', '\n']) && !value.contains(['\r', '\n']) {
        let again = Op { path: path.into(), value: value.into(), string: o.string, delete: false, create: false };
        match set(&out, format, &again) {
            Err(e) => panic!(
                "set, then the same path no longer resolves: {}\n{}\nout {:?}",
                String::from_utf8_lossy(&e.text()),
                ctx(),
                String::from_utf8_lossy(&out)
            ),
            Ok(r2) => {
                assert_eq!(r2.old, r2.text, "set did not read back\n{}\nout {:?}", ctx(), String::from_utf8_lossy(&out))
            }
        }
    }
    if format != Format::Json {
        return;
    }
    let Some((mut doc, unique)) = decode(src) else { return };
    if !unique {
        return;
    }
    let Some((got, _)) = decode(&out) else {
        panic!("valid JSON became invalid\n{}\nout {:?}", ctx(), String::from_utf8_lossy(&out));
    };
    let Ok(segs) = parse_path(path.as_bytes()) else { return };
    if o.create || segs.iter().any(|s| s.is_index || s.bracket) {
        return;
    }
    let keys: Vec<String> = segs.iter().map(|s| String::from_utf8_lossy(&s.key).into_owned()).collect();
    let want = if o.delete {
        None
    } else {
        if value.contains('\n') || !o.string {
            return; // only --string values have one obvious JSON form
        }
        Some(J::Str(value.to_string()))
    };
    if !model_set(&mut doc, &keys, want) {
        return;
    }
    assert_eq!(doc, got, "result differs from the model\n{}\nout {:?}", ctx(), String::from_utf8_lossy(&out));
}

fn fuzz_seeds() -> Vec<(Vec<u8>, String, String, u8)> {
    let v = |s: &str, p: &str, val: &str, f: u8| (s.as_bytes().to_vec(), p.to_string(), val.to_string(), f);
    vec![
        v(CF, "DistributionConfig.Enabled", "false", 0),
        v(CF, "DistributionConfig.Origins.Items[1].Id", "web", 4),
        v(CF, "DistributionConfig.Aliases.Items", "[a.example.com]", 0),
        v(CF, "ETag", "", 2),
        v(r#"{"a":{"b":[1,2,{"c":null}]},"d":"x"}"#, "a.b[2].c", r#"{"k": [true]}"#, 0),
        v("{}", "new.deep.key", "1", 8),
        v("a:\n  b: 1\n  c: [x, y]\nd: |\n  text\n", "a.b", "2", 1),
        v("steps:\n  - name: build\n    run: make\n  - name: test\n", "steps[test].run", "go test", 1),
        v("a: {b: 1, c: 2} # note\n", "a.c", "multi\nline", 1),
        v("- 1\n- 2\n", "[1]", "", 3),
    ]
}

/// xorshift64*: a fixed-seed generator (no dependency, same cases on every run).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545F4914F6CDD1D)
    }
    fn n(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// FuzzSet: the seeds, then seeded mutations of documents, paths, values and
/// flags (Go's fuzzer explored the same space from the same seeds).
#[test]
fn fuzz_set_properties() {
    let seeds = fuzz_seeds();
    for (src, p, val, f) in &seeds {
        fuzz_set_one(src, p, val, *f);
    }
    let docs: Vec<&[u8]> = seeds.iter().map(|s| s.0.as_slice()).chain([WORKFLOW.as_bytes()]).collect();
    let paths = [
        "a",
        "a.b",
        "a.c",
        "b",
        "d",
        "[0]",
        "[1]",
        "a.b[2].c",
        "steps[test].run",
        "steps[0]",
        "ETag",
        "new.deep.key",
        "DistributionConfig.Enabled",
        "DistributionConfig.Origins.Items[1].Id",
        "DistributionConfig.Origins.Items[api].DomainName",
        "\"a.b\".c",
        "jobs.deploy.needs[1]",
        "env.REGION",
        "on.push.branches",
        "x.y.z",
    ];
    let values = [
        "",
        "1",
        "x",
        "false",
        "null",
        "[a, b]",
        "{}",
        "{\"k\": 1}",
        "a: b",
        "multi\nline",
        "it's",
        "\"q\"",
        "- a\n- b\n",
        "é",
    ];
    let bytes: &[u8] = b"{}[]:,\"' \n\t#-ab1.\\/&*|>\r";
    let mut r = Rng(0x9E3779B97F4A7C15);
    for _ in 0..30000 {
        let mut src = docs[r.n(docs.len())].to_vec();
        for _ in 0..r.n(4) {
            let at = r.n(src.len() + 1);
            match r.n(3) {
                0 => src.insert(at, bytes[r.n(bytes.len())]),
                1 if at < src.len() => {
                    src.remove(at);
                }
                _ if at < src.len() => src[at] = bytes[r.n(bytes.len())],
                _ => {}
            }
        }
        let path = paths[r.n(paths.len())];
        let value = values[r.n(values.len())];
        fuzz_set_one(&src, path, value, r.n(16) as u8);
    }
}
