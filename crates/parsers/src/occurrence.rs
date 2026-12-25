#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    pub kind: &'static str,
    pub receiver: Option<String>,
    pub alias: Option<String>,
}

/// Single-line lexical hints. An alias belongs only to its own import item.
pub fn context(line: &[u8], start: usize, end: usize, ext: &str, role: &str) -> Context {
    let mut result = Context { kind: "reference", receiver: None, alias: None };
    let Some(word) = line.get(start..end) else { return result };
    let before = String::from_utf8_lossy(&line[..start]);
    let after = String::from_utf8_lossy(&line[end..]);
    let left = before.trim_end();
    let right = after.trim_start();
    let source = String::from_utf8_lossy(line);
    let first = source.split_whitespace().next().unwrap_or_default();
    let import = match ext {
        "py" | "pyi" => first == "import" || (first == "from" && source.split_whitespace().any(|s| s == "import")),
        "rs" => first == "use" || source.trim_start().starts_with("pub use "),
        "ts" | "tsx" | "js" | "jsx" | "go" => first == "import",
        _ => false,
    };
    if import {
        result.kind = "import";
        let is_ident = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
        if let Some(rest) = right.strip_prefix("as").filter(|s| s.starts_with(char::is_whitespace)) {
            let alias = rest.trim_start();
            let end = alias.find(|c| !is_ident(c)).unwrap_or(alias.len());
            result.alias = (end > 0).then(|| alias[..end].to_owned());
        } else if left.split_whitespace().next_back() == Some("as")
            || (ext == "go" && left == "import" && right.starts_with(['"', '`']))
        {
            result.alias = Some(String::from_utf8_lossy(word).into_owned());
        }
        return result;
    }
    if matches!(role, "def" | "decl" | "definition" | "declaration") {
        result.kind = "definition";
        return result;
    }
    if let Some(prefix) = left.strip_suffix('.').or_else(|| left.strip_suffix("::")).or_else(|| left.strip_suffix("->"))
    {
        let receiver = prefix.trim_end().trim_end_matches('?');
        let name = receiver.rsplit(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')).next().unwrap_or("");
        result.receiver = (!name.is_empty()).then(|| name.to_owned());
    }
    if role == "call" || right.starts_with('(') || crate::arguments::find_call_open(line, end, ext).is_some() {
        result.kind = "call";
    } else if (right.starts_with('=') && !right.starts_with("==") && !right.starts_with("=>"))
        || right.starts_with(":=")
    {
        result.kind = "assignment";
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(line: &str, needle: &str, ext: &str, role: &str) -> Context {
        let start = line.find(needle).unwrap();
        context(line.as_bytes(), start, start + needle.len(), ext, role)
    }

    #[test]
    fn definitions_calls_receivers_and_assignments() {
        assert_eq!(get("def run():", "run", "py", "definition").kind, "definition");
        let call = get("client.fetch()", "fetch", "py", "call");
        assert_eq!(call.kind, "call");
        assert_eq!(call.receiver.as_deref(), Some("client"));
        let rs_call = get("OpsError::invalid(msg)", "invalid", "rs", "call");
        assert_eq!(rs_call.kind, "call");
        assert_eq!(rs_call.receiver.as_deref(), Some("OpsError"));
        let cpp_call = get("ptr->fetch(1)", "fetch", "cpp", "call");
        assert_eq!(cpp_call.kind, "call");
        assert_eq!(cpp_call.receiver.as_deref(), Some("ptr"));
        assert_eq!(get("result = value", "result", "py", "reference").kind, "assignment");
        assert_eq!(get("if a == b:", "a", "py", "reference").kind, "reference");
    }

    #[test]
    fn byte_ranges_and_unicode_receiver() {
        let bytes = b"obj.\xFFfetch()";
        let c = context(bytes, 5, 10, "py", "call");
        assert_eq!(c.kind, "call");
        let c = get("clienté.fetch()", "fetch", "py", "call");
        assert_eq!(c.receiver.as_deref(), Some("clienté"));
        assert_eq!(get("let name = value", "value", "rs", "reference").kind, "reference");
    }

    #[test]
    fn imports_and_aliases() {
        let list = "    from pkg import one as a, two as b, three";
        assert_eq!(get(list, "two", "py", "ref").alias.as_deref(), Some("b"));
        assert_eq!(get(list, "three", "py", "ref").alias, None);
        assert_eq!(get("import os as operating", "os", "py", "reference").alias.as_deref(), Some("operating"));
        assert_eq!(get("from pkg import item as local", "item", "py", "reference").alias.as_deref(), Some("local"));
        assert_eq!(get("use crate::thing;", "thing", "rs", "reference").kind, "import");
        assert_eq!(
            get("import { thing as local } from 'pkg';", "thing", "ts", "reference").alias.as_deref(),
            Some("local")
        );
        assert_eq!(get("import thing", "thing", "go", "reference").kind, "import");
    }
}
