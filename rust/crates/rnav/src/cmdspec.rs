//! The command registry: Go's internal/cmdspec, ported. The command
//! surface (`rnav help`, the usage text) and `rnav <command> --help` are
//! printed from it (front.rs). While the Go tree exists, `cargo test`
//! checks this table against internal/cmdspec/cmdspec.go entry by entry
//! (tests below), so the two cannot drift; scripts/rs-ci-diff compares the
//! printed help of every command and topic as well.

/// Groups commands by mutation semantics (the usage text's sections).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category {
    Read,
    Edit,
    Meta,
}

/// One command-line flag; `arg` is the value placeholder ("" for a bool).
pub struct Flag {
    pub name: &'static str,
    pub arg: &'static str,
    pub help: &'static str,
}

/// One entry of the command surface.
pub struct Command {
    pub name: &'static str,
    pub category: Category,
    pub args: &'static str,
    pub summary: &'static str,
    pub flags: &'static [Flag],
}

/// The rnav 1.x command surface, in display order within each category.
pub const REGISTRY: &[Command] = &[
    Command {
        name: "orient",
        category: Category::Read,
        args: "[name]",
        summary: "Find symbols by name (filter with --kind, --lang, --glob, --in, --grep), or overview the repo or a directory.",
        flags: &[
            Flag { name: "grep", arg: "<re>", help: "filter symbols by name (regex)" },
            Flag { name: "glob", arg: "<pat>", help: "restrict to files matching the glob" },
            Flag { name: "in", arg: "<scope>", help: "restrict to a file or directory (repeatable, or comma-separated)" },
            Flag { name: "lang", arg: "<id>", help: "restrict to one language" },
            Flag { name: "kind", arg: "<k>", help: "restrict to one symbol kind" },
            Flag { name: "address", arg: "", help: "print the shortest address that names the target uniquely" },
            Flag { name: "ballot", arg: "", help: "number the results, so you can pick some by number" },
        ],
    },
    Command {
        name: "focus",
        category: Category::Read,
        args: "<target>...",
        summary: "Read code: a file's outline (or its source, if short), a symbol (file:Symbol, Class:method or a bare Symbol), lines (file:a-b) or a span (file:Sym1-Sym2). Several targets in one call.",
        flags: &[
            Flag { name: "pad", arg: "<n>", help: "widen the region by n lines each side (read a neighbourhood, not a definition)" },
        ],
    },
    Command {
        name: "files",
        category: Category::Read,
        args: "<pattern>...",
        summary: "Search file contents for literal text (several patterns match any of them; --regex for a regex), or list paths matching a glob (when the pattern has ** or */).",
        flags: &[
            Flag { name: "context", arg: "<n>", help: "print ±n lines around each hit, merged per file, symbols named" },
            Flag { name: "in", arg: "<scope>", help: "only files under this path" },
            Flag { name: "word", arg: "", help: "only word-bounded hits" },
            Flag { name: "regex", arg: "", help: "treat the pattern(s) as Go regular expressions (RE2); default is literal" },
            Flag { name: "ballot", arg: "", help: "number the results, so you can pick some by number" },
            Flag { name: "in-loop", arg: "", help: "only hits inside a loop or iterating block (N+1 hunting)" },
            Flag { name: "json", arg: "", help: "machine-readable output: one JSON object listing every hit (https://github.com/jordw/rnav/blob/main/docs/json.md)" },
        ],
    },
    Command {
        name: "refs",
        category: Category::Read,
        args: "<Symbol>",
        summary: "List the code uses of a name, each tagged def, call or ref; mentions in comments and strings are counted, not listed.",
        flags: &[
            Flag { name: "in", arg: "<scope>", help: "only files under this path" },
            Flag { name: "ballot", arg: "", help: "number the uses, so you can pick some by number" },
            Flag { name: "in-loop", arg: "", help: "only uses inside a loop or iterating block (N+1 hunting)" },
            Flag { name: "json", arg: "", help: "machine-readable output: one JSON object listing every use (https://github.com/jordw/rnav/blob/main/docs/json.md)" },
        ],
    },
    Command {
        name: "changed",
        category: Category::Read,
        args: "[<rev> | <a>..<b> | --since <rev>]",
        summary: "Symbols added, removed or modified per file: working tree vs HEAD (default), since <rev> (including uncommitted changes), one commit, or a range.",
        flags: &[
            Flag { name: "since", arg: "<rev>", help: "compare <rev> to the working tree (commits since it, plus uncommitted and untracked changes)" },
            Flag { name: "in", arg: "<scope>", help: "only files under this path" },
            Flag { name: "json", arg: "", help: "machine-readable output: one JSON object per changed file, one per line (https://github.com/jordw/rnav/blob/main/docs/json.md)" },
        ],
    },
    Command {
        name: "plan",
        category: Category::Edit,
        args: "rename Old --to New | replace --old X --new Y | drop --in file:lo-hi | drop --match X | set <file> <path> <value>",
        summary: "Preview an edit without changing any file: the numbered list of sites a rename or drop --match will vote on, or what a replace, drop or set would change.",
        flags: &[
            Flag { name: "in", arg: "<target>", help: "scope the intent to a file/dir, or a line range (file:lo-hi) for replace/drop" },
            Flag { name: "to", arg: "<name>", help: "rename: the new name" },
            Flag { name: "old", arg: "<text|@file|@->", help: "replace: the text to find (literal); omit for a range replace" },
            Flag { name: "new", arg: "<text|@file|@->", help: "replace: the replacement text (@- reads stdin; @@x is a literal @x)" },
            Flag { name: "edits", arg: "<@file|@->", help: "replace: several <<<<<<< old / ======= / >>>>>>> new blocks, applied in order, all-or-nothing (stdin is read by default when --old/--new are absent)" },
            Flag { name: "all", arg: "", help: "replace: allow the old text to match more than one site" },
            Flag { name: "match", arg: "<text>", help: "drop: delete every line containing this literal text; voted" },
            Flag { name: "round", arg: "<tight|wide|widest>", help: "rename: how far from the definition to look (default widest: the whole repo)" },
            Flag { name: "expand", arg: "<ids|all>", help: "rename: show the listed sites with their whole enclosing symbol, to decide the ones you were unsure of" },
            Flag { name: "substring", arg: "", help: "rename: match the token inside larger identifiers, case-variant aware (old→new, Old→New, OLD→NEW); voted" },
            Flag { name: "value", arg: "<text|@file|@->", help: "set: the value (instead of the positional <value>); parsed as a JSON/YAML scalar or flow literal" },
            Flag { name: "string", arg: "", help: "set: write the value as a string whatever it looks like (42 → \"42\")" },
            Flag { name: "create", arg: "", help: "set: also create missing intermediate maps (a missing final key is always inserted)" },
            Flag { name: "delete", arg: "", help: "set: remove the key or list item at the path" },
        ],
    },
    Command {
        name: "commit",
        category: Category::Edit,
        args: "rename … <mask> | replace … | insert --after|--before <addr> | drop --in file:lo-hi | drop --match X <mask> | set <file> <path> <value> | create <path>",
        summary: "Apply an edit, all-or-nothing; it stops if a file changed since rnav read it (or, for a vote, since the plan). rename and drop --match take a vote mask (1 change, 0 skip, ? unsure); replace, insert, drop --in, set and create apply directly.",
        flags: &[
            Flag { name: "verify", arg: "", help: "run the build check after the splice (.rnav/verify script, else $RNAV_VERIFY_CMD, else `go vet ./...`); exits 3 if none is configured" },
            Flag { name: "verify=related", arg: "", help: "as --verify, with $RNAV_RELATED_TESTS set to the tests mapped from the changed files" },
            Flag { name: "in", arg: "<target>", help: "as for plan: the scope, or the file, file:Symbol or file:lo-hi to edit" },
            Flag { name: "to", arg: "<name>", help: "rename: the new name" },
            Flag { name: "round", arg: "<tight|wide|widest>", help: "rename: the round the plan was made with" },
            Flag { name: "substring", arg: "", help: "rename: as planned with --substring" },
            Flag { name: "old", arg: "<text|@file|@->", help: "replace: the text to find (see plan)" },
            Flag { name: "new", arg: "<text|@file|@->", help: "replace: the replacement text (see plan)" },
            Flag { name: "edits", arg: "<@file|@->", help: "replace: batched conflict-marker edits (see plan)" },
            Flag { name: "match", arg: "<text>", help: "drop: the text the plan matched" },
            Flag { name: "code", arg: "", help: "rename: rename every code occurrence in one call, no plan or mask (refused when the name is ambiguous)" },
            Flag { name: "all", arg: "", help: "replace: allow the old text to match more than one site" },
            Flag { name: "force", arg: "", help: "rename/drop: apply a vote with no matching plan on record; rename --code: accept a name with several definitions as one symbol" },
            Flag { name: "content", arg: "<text|@file>", help: "create: the new file's contents; insert: the text to insert" },
            Flag { name: "after", arg: "<addr>", help: "insert: below file:Symbol (a blank line between), below file:N, or at the end of file" },
            Flag { name: "before", arg: "<addr>", help: "insert: above file:Symbol (and its doc comment), above file:N, or at the start of file" },
            Flag { name: "value", arg: "<text|@file|@->", help: "set: the value (see plan)" },
            Flag { name: "string", arg: "", help: "set: write the value as a string" },
            Flag { name: "create", arg: "", help: "set: also create missing intermediate maps" },
            Flag { name: "delete", arg: "", help: "set: remove the key or list item at the path" },
        ],
    },
    Command {
        name: "install",
        category: Category::Meta,
        args: "",
        summary: "Write rnav's agent cheatsheet into ~/.claude/CLAUDE.md as a managed block, replaced in place when a new rnav changes it.",
        flags: &[
            Flag { name: "target", arg: "<path>", help: "file to manage (default: ~/.claude/CLAUDE.md)" },
            Flag { name: "uninstall", arg: "", help: "remove the managed block instead of writing it" },
            Flag { name: "print", arg: "", help: "print the block to stdout; write nothing" },
            Flag { name: "dry-run", arg: "", help: "report what would change without writing" },
        ],
    },
    Command {
        name: "verify",
        category: Category::Meta,
        args: "[changed files]",
        summary: "Run the build check that --verify uses. --detect shows what it would run; --save [cmd] stores one in .rnav/verify.",
        flags: &[
            Flag { name: "detect", arg: "", help: "print the configured check and the one detected from the project layout" },
            Flag { name: "save", arg: "", help: "write .rnav/verify from the given command, or the detected one" },
            Flag { name: "related", arg: "", help: "set $RNAV_RELATED_TESTS from the given changed files" },
        ],
    },
    Command {
        name: "version",
        category: Category::Meta,
        args: "",
        summary: "Print rnav's version (also --version).",
        flags: &[
        ],
    },
];

/// cmdspec.Lookup: the command named exactly `name` (bytes, as argv).
pub fn lookup(name: &[u8]) -> Option<&'static Command> {
    REGISTRY.iter().find(|c| c.name.as_bytes() == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Go's string literal body (the escapes cmdspec.go uses).
    fn unquote(s: &str) -> String {
        let mut out = String::new();
        let mut it = s.chars();
        while let Some(c) = it.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(c) => out.push(c),
                None => {}
            }
        }
        out
    }

    /// The Go string literals in `s`, in order.
    fn strings_in(s: &str) -> Vec<String> {
        let b = s.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'"' {
                let mut j = i + 1;
                while b[j] != b'"' {
                    j += if b[j] == b'\\' { 2 } else { 1 };
                }
                out.push(unquote(&s[i + 1..j]));
                i = j + 1;
            } else {
                i += 1;
            }
        }
        out
    }

    /// The Registry literal of internal/cmdspec/cmdspec.go, parsed: one
    /// (name, category, args, summary, flags) per entry.
    #[allow(clippy::type_complexity)]
    fn go_registry() -> Vec<(String, String, String, String, Vec<Vec<String>>)> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../internal/cmdspec/cmdspec.go");
        let Ok(src) = std::fs::read_to_string(path) else {
            // The Go tree is gone (scripts/remove-go): the surface tests
            // below pin the table on their own.
            return Vec::new();
        };
        let start = src.find("var Registry = []Command{").expect("Registry");
        let end = src[start..].find("\n}\n").expect("end of Registry") + start;
        let mut out = Vec::new();
        for blk in src[start..end].split("\n\t{\n").skip(1) {
            let field = |key: &str| -> String {
                let line = blk.lines().find(|l| l.trim_start().starts_with(key)).unwrap_or_else(|| panic!("{key}"));
                let v = &line[line.find(':').unwrap() + 1..];
                strings_in(v).into_iter().next().unwrap_or_else(|| v.trim().trim_end_matches(',').to_string())
            };
            let flags = blk.lines().filter(|l| l.trim_start().starts_with("{\"")).map(strings_in).collect();
            out.push((field("Name:"), field("Category:"), field("Args:"), field("Summary:"), flags));
        }
        out
    }

    #[test]
    fn registry_matches_go() {
        let go = go_registry();
        if go.is_empty() {
            return;
        }
        assert_eq!(go.len(), REGISTRY.len(), "number of commands");
        for (g, r) in go.iter().zip(REGISTRY) {
            assert_eq!(g.0, r.name);
            assert_eq!(g.1, format!("Category{:?}", r.category), "{}", r.name);
            assert_eq!(g.2, r.args, "{}", r.name);
            assert_eq!(g.3, r.summary, "{}", r.name);
            let flags: Vec<Vec<String>> =
                r.flags.iter().map(|f| vec![f.name.to_string(), f.arg.to_string(), f.help.to_string()]).collect();
            assert_eq!(g.4, flags, "{} flags", r.name);
        }
    }

    #[test]
    fn lookup_is_exact() {
        assert_eq!(lookup(b"orient").map(|c| c.name), Some("orient"));
        assert!(lookup(b"Orient").is_none());
        assert!(lookup(b"help").is_none());
        assert!(lookup(b"").is_none());
    }

    /// internal/cmdspec cmdspec_test.go TestRegistrySurface: the shipped
    /// command surface, pinned (changing it is a design decision).
    #[test]
    fn registry_surface() {
        use Category::*;
        let want = [
            ("orient", Read),
            ("focus", Read),
            ("files", Read),
            ("refs", Read),
            ("changed", Read),
            ("plan", Edit),
            ("commit", Edit),
            ("install", Meta),
            ("verify", Meta),
            ("version", Meta),
        ];
        assert_eq!(REGISTRY.len(), want.len(), "number of commands");
        for c in REGISTRY {
            let Some((_, cat)) = want.iter().find(|(n, _)| *n == c.name) else {
                panic!("unexpected command {:?}", c.name)
            };
            assert_eq!(c.category, *cat, "{}", c.name);
            assert!(!c.summary.is_empty(), "{}: empty summary", c.name);
        }
    }

    /// TestLookup, TestLookupVersion.
    #[test]
    fn lookup_like_go() {
        assert_eq!(lookup(b"plan").map(|c| c.name), Some("plan"));
        assert!(lookup(b"nope").is_none());
        assert_eq!(lookup(b"version").map(|c| c.category), Some(Category::Meta));
        for gone in ["index", "status"] {
            assert!(lookup(gone.as_bytes()).is_none(), "{gone} is unimplemented and must not be in the registry");
        }
    }

    /// TestHelpTextIsPlain: no design-doc references or internal jargon.
    #[test]
    fn help_text_is_plain() {
        for c in REGISTRY {
            for s in std::iter::once(c.summary).chain(c.flags.iter().map(|f| f.help)) {
                for bad in ["§", "DESIGN.md", "-> Plan", "handle", "hunk"] {
                    assert!(!s.contains(bad), "{}: help text {s:?} contains {bad:?}", c.name);
                }
            }
        }
    }
}
