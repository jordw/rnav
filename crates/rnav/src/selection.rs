use crate::{bstr, refscmd::Hit};
use parsers::go_imports::{imports, Imports};
use std::collections::HashMap;

#[derive(Default, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Filter {
    pub receiver: Option<String>,
    pub package: Option<String>,
    pub import_path: Option<String>,
    #[serde(default)]
    pub aliases: bool,
    #[serde(skip)]
    cache: HashMap<String, Imports>,
    #[serde(skip)]
    package_files: HashMap<String, bool>,
}

pub(crate) fn package_dir(root: &str, cwd: &str, dir: &str) -> Result<String, String> {
    if dir.is_empty() {
        return Err("empty package directory".into());
    }
    let path = bstr::os(cwd).join(bstr::os(dir));
    let abs = path.canonicalize().map_err(|e| format!("{dir}: {e}"))?;
    let base = bstr::os(root).canonicalize().map_err(|e| e.to_string())?;
    let rel = abs.strip_prefix(base).map_err(|_| "package outside repository")?;
    if !abs.is_dir() {
        return Err("expected a Go package directory".into());
    }
    Ok(bstr::from_os(rel.as_os_str()).replace('\\', "/"))
}

pub(crate) fn in_package(path: &str, dir: &str) -> bool {
    path.ends_with(".go") && path.rsplit_once('/').map_or("", |(d, _)| d) == dir
}

pub(crate) fn member(path: &str, data: &[u8]) -> bool {
    parsers::go_imports::package_name(data).is_some_and(|name| !(path.ends_with("_test.go") && name.ends_with("_test")))
}

impl Filter {
    pub fn parse(root: &str, cwd: &str, args: &[String]) -> Result<(Self, Vec<String>), String> {
        let mut f = Self::default();
        let mut rest = Vec::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let slot = match a.as_str() {
                "--receiver" => &mut f.receiver,
                "--package" => &mut f.package,
                "--import" => &mut f.import_path,
                "--aliases" => {
                    f.aliases = true;
                    continue;
                }
                _ => {
                    rest.push(a.clone());
                    continue;
                }
            };
            let value = it
                .next()
                .filter(|v| !v.is_empty() && !v.starts_with("--"))
                .ok_or_else(|| format!("{a} needs a value"))?;
            if slot.replace(value.clone()).is_some() {
                return Err(format!("duplicate {a}"));
            }
        }
        f.normalize(root, cwd)?;
        Ok((f, rest))
    }

    pub fn normalize(&mut self, root: &str, cwd: &str) -> Result<(), String> {
        if let Some(dir) = &self.package {
            self.package = Some(package_dir(root, cwd, dir)?);
        }
        Ok(())
    }

    pub fn path(&self, path: &str) -> bool {
        self.package.as_ref().is_none_or(|d| in_package(path, d))
            && (!(self.aliases || self.import_path.is_some()) || path.ends_with(".go"))
    }

    pub fn import(&mut self, h: &Hit) -> Option<&(std::sync::Arc<str>, bool)> {
        if !h.rel.ends_with(".go") {
            return None;
        }
        self.cache.entry(h.rel.clone()).or_insert_with(|| imports(&h.data)).selectors.get(&h.occ.byte)
    }

    pub fn accepts(&mut self, h: &Hit, name: &[u8]) -> bool {
        if !self.path(&h.rel) {
            return false;
        }
        if self.package.is_some()
            && !*self.package_files.entry(h.rel.clone()).or_insert_with(|| member(&h.rel, &h.data))
        {
            return false;
        }
        if self.receiver.is_some() || self.aliases || self.import_path.is_some() {
            if !matches!(h.occ.class, refs::Class::Code) {
                return false;
            }
            if let Some(receiver) = &self.receiver {
                let start = h.occ.byte;
                let base = start - (h.occ.col - 1);
                let ctx = parsers::occurrence::context(
                    &h.data[base..start + name.len()],
                    start - base,
                    start - base + name.len(),
                    "",
                    "ref",
                );
                if ctx.receiver.as_ref() != Some(receiver) {
                    return false;
                }
            }
            if self.aliases || self.import_path.is_some() {
                let Some((path, _)) = self.import(h) else {
                    return false;
                };
                let path = path.clone();
                if self.import_path.as_deref().is_some_and(|p| p != path.as_ref()) {
                    return false;
                }
            }
        }
        true
    }
}
