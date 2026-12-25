//! Language-neutral lexical selection filters (`--receiver`, `--in`).
use crate::{files, refscmd::Hit};

#[derive(Default, Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Filter {
    pub receiver: Option<String>,
    #[serde(rename = "in")]
    pub scope: Option<String>,
}

impl Filter {
    pub fn parse(root: &str, cwd: &str, args: &[String]) -> Result<(Self, Vec<String>), String> {
        let mut f = Self::default();
        let mut rest = Vec::new();
        let mut scopes = Vec::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--receiver" => {
                    let value = it
                        .next()
                        .filter(|v| !v.is_empty() && !v.starts_with("--"))
                        .ok_or_else(|| format!("{a} needs a value"))?;
                    if f.receiver.replace(value.clone()).is_some() {
                        return Err(format!("duplicate {a}"));
                    }
                }
                "--in" => {
                    let value = it
                        .next()
                        .filter(|v| !v.is_empty() && !v.starts_with("--"))
                        .ok_or_else(|| format!("{a} needs a value"))?;
                    for s in value.split(',') {
                        let s = s.trim();
                        if !s.is_empty() {
                            scopes.push(files::rebase_arg_from(root, cwd, s));
                        }
                    }
                }
                _ => rest.push(a.clone()),
            }
        }
        if !scopes.is_empty() {
            f.scope = Some(scopes.join(","));
        }
        Ok((f, rest))
    }

    pub fn normalize(&mut self, root: &str, cwd: &str) {
        if let Some(scope) = &self.scope {
            let parts: Vec<String> = scope
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| files::rebase_arg_from(root, cwd, s))
                .collect();
            self.scope = if parts.is_empty() { None } else { Some(parts.join(",")) };
        }
    }

    pub fn accepts(&self, h: &Hit, name: &[u8]) -> bool {
        let Some(receiver) = &self.receiver else { return true };
        if !matches!(h.occ.class, refs::Class::Code) {
            return false;
        }
        let start = h.occ.byte;
        let base = start - (h.occ.col - 1);
        let ctx = parsers::occurrence::context(
            &h.data[base..start + name.len()],
            start - base,
            start - base + name.len(),
            "",
            "ref",
        );
        ctx.receiver.as_ref() == Some(receiver)
    }
}
