//! Versioned JSON transport for scripts (`rnav batch --json`).
//! Thin JSON-RPC adapter over `ops`.
use crate::bstr;
use crate::files::Out;
use crate::ops::{self, ErrorKind, OpsError, Target};
use crate::selection::Filter;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    schema: u32,
    request: Request,
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Files {
        pattern: String,
    },
    Refs {
        name: String,
        #[serde(default)]
        include_noncode: bool,
        #[serde(default)]
        syntax: bool,
        #[serde(default)]
        filter: Filter,
    },
    Symbols {
        path: Option<String>,
        kind: Option<String>,
        name: Option<String>,
    },
    Plan {
        files: Vec<Target>,
    },
    Commit {
        files: Vec<Target>,
        #[serde(default)]
        verify: bool,
    },
}

fn dispatch() -> Result<(Value, i32), OpsError> {
    let envelope: Envelope =
        serde_json::from_reader(std::io::stdin().lock()).map_err(|e| OpsError::invalid(e.to_string()))?;
    if envelope.schema != 1 {
        return Err(OpsError::invalid("unsupported batch schema"));
    }
    let root = std::env::current_dir().map_err(|e| OpsError::invalid(e.to_string()))?;
    if !Path::new(&root).join(".git").exists() {
        return Err(OpsError::invalid("run batch from the Git root"));
    }
    let root = bstr::from_os(root.as_os_str());
    match envelope.request {
        Request::Files { pattern } => {
            let paths = ops::list_files(&root, &pattern)?;
            Ok((json!({"files": paths}), 0))
        }
        Request::Refs { name, include_noncode, syntax, mut filter } => {
            filter.normalize(&root, &root);
            let rows = ops::select_refs(&root, &name, include_noncode, syntax, &filter)?;
            Ok((json!({"references": rows}), 0))
        }
        Request::Symbols { path, kind, name } => {
            let rows = ops::list_symbols(&root, path.as_deref(), kind.as_deref(), name.as_deref())?;
            Ok((json!({"symbols": rows}), 0))
        }
        Request::Plan { files } => {
            let outcome = ops::apply_targets(&root, files, false, false, &[])?;
            Ok((serde_json::to_value(outcome).unwrap(), 0))
        }
        Request::Commit { files, verify } => {
            let outcome = ops::apply_targets(&root, files, true, verify, &[])?;
            let code = outcome.verification.as_ref().map_or(0, |v| v.code);
            Ok((serde_json::to_value(outcome).unwrap(), code))
        }
    }
}

pub fn run(args: &[Vec<u8>], o: &mut Out) -> i32 {
    if args.len() != 1 || args[0] != b"--json" {
        o.stderr.extend_from_slice(b"usage: rnav batch --json < request.json (see docs/batch.md)\n");
        return 2;
    }
    match dispatch() {
        Ok((value, code)) => {
            o.stdout.extend_from_slice(format!("{}\n", json!({"schema": 1, "result": value})).as_bytes());
            code
        }
        Err(err) => {
            let kind = match err.kind {
                ErrorKind::Stale => "stale",
                ErrorKind::Invalid => "invalid",
            };
            o.stdout.extend_from_slice(
                format!("{}\n", json!({"schema": 1, "error": {"kind": kind, "message": err.message}})).as_bytes(),
            );
            1
        }
    }
}
