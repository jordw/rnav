//! Everything rnav prints that is not a command's work: the usage text (no
//! arguments, `-h`, `--help`, an unknown command), `rnav help [topic]`,
//! `rnav <command> --help|-h`, and `rnav version`. A port of main.go's main,
//! runHelp, printCommandHelp, printSurface and versionString.
//!
//! main.rs asks [`native_key`] which allow-list name an invocation falls
//! under: `help` (the usage text, `help`, `<x> --help`, an unknown command),
//! `version`, or the command itself.

use crate::cmdspec::{self, Category, Command};
use crate::files::Out;
use crate::gocompat::{quote, to_lower};
use crate::tabwriter::TabWriter;

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

/// AGENTS.md, as Go's `//go:embed AGENTS.md` (install.rs writes it).
pub const AGENT_DOC: &str = embedded::AGENT_DOC;

/// `rnav version` (build.rs; buildvcs.rs says how it is made).
pub const VERSION: &str = env!("RNAV_VERSION_STRING");

/// The allow-list name argv falls under, in the order Go's main tests them:
/// `help` for no arguments, `-h`/`--help`, `help`, `<x> --help|-h` and an
/// unknown command (the usage on stderr); `version` for `version` and
/// `--version`; `__ensure-index` for Go's hidden entry when RNAV_FROM_RS=1
/// asks for it; one of this binary's `__` test hooks when `on` (the
/// allow-list) has it switched on; otherwise argv[1], a command.
pub fn native_key(args: &[Vec<u8>], from_rs: bool, on: &dyn Fn(&str) -> bool) -> String {
    let Some(a0) = args.first() else { return "help".into() };
    match a0.as_slice() {
        b"-h" | b"--help" | b"help" => return "help".into(),
        b"version" | b"--version" => return "version".into(),
        _ => {}
    }
    if args.len() == 2 && (args[1] == b"--help" || args[1] == b"-h") {
        return "help".into();
    }
    if let Some(hook) = HOOKS.iter().find(|h| h.as_bytes() == a0.as_slice()) {
        if on(hook) || (*hook == "__ensure-index" && args.len() == 1 && from_rs) {
            return hook.to_string();
        }
    }
    if cmdspec::lookup(a0).is_none() {
        return "help".into();
    }
    String::from_utf8_lossy(a0).into_owned()
}

/// This binary's hidden entries (main.rs): test hooks, and Go's
/// `__ensure-index`. To Go, each is an unknown command.
const HOOKS: &[&str] = &["__ensure-index", "__symdump", "__build-index", "__buildvcs", "__setdump"];

/// The `help` key's work (see native_key): returns the exit code.
pub fn run_help_key(args: &[Vec<u8>], o: &mut Out) -> i32 {
    match args.first().map(Vec::as_slice) {
        None | Some(b"-h") | Some(b"--help") => {
            o.stdout.extend_from_slice(&surface());
            0
        }
        Some(b"help") => run_help(&args[1..], o),
        Some(_) if args.len() == 2 && (args[1] == b"--help" || args[1] == b"-h") => run_help(&args[..1], o),
        Some(a0) => {
            o.stderr.extend_from_slice(format!("rnav: unknown command {}\n\n", quote(a0)).as_bytes());
            o.stderr.extend_from_slice(&surface());
            2
        }
    }
}

/// `rnav version` / `--version` (any further arguments are ignored).
pub fn run_version(o: &mut Out) -> i32 {
    o.stdout.extend_from_slice(VERSION.as_bytes());
    o.stdout.push(b'\n');
    0
}

/// helpAliases: the names an agent reaches for, onto the topic covering them.
const ALIASES: &[(&str, &str)] = &[
    ("orient", "focus"),
    ("read", "focus"),
    ("address", "focus"),
    ("addresses", "focus"),
    ("files", "search"),
    ("refs", "search"),
    ("grep", "search"),
    ("edit", "replace"),
    ("create", "replace"),
    ("commit", "replace"),
    ("plan", "replace"),
    ("vote", "rename"),
    ("mask", "rename"),
    ("ballot", "rename"),
    ("json", "set"),
    ("yaml", "set"),
];

fn topic_body(name: &[u8]) -> Option<&'static str> {
    embedded::HELP_TOPICS.iter().find(|(t, _)| t.as_bytes() == name).map(|(_, b)| *b)
}

fn topic_list() -> String {
    embedded::HELP_TOPICS.iter().map(|(t, _)| *t).collect::<Vec<_>>().join(", ")
}

/// runHelp: `rnav help` (the surface and the topic list), `rnav help
/// <topic|alias|command>`, `rnav help all`.
fn run_help(args: &[Vec<u8>], o: &mut Out) -> i32 {
    let out = &mut o.stdout;
    let Some(arg) = args.first() else {
        out.extend_from_slice(&surface());
        out.extend_from_slice(
            format!("\nTopics (rnav help <topic>, or rnav help all):\n  {}\n", topic_list()).as_bytes(),
        );
        out.extend_from_slice(b"rnav help <command> lists the command's flags.\n");
        return 0;
    };
    let mut topic = to_lower(arg);
    // A command name prints its usage and flags, then the topic covering it.
    let cmd = cmdspec::lookup(&topic);
    if let Some(c) = cmd {
        command_help(out, c);
    }
    if topic == b"all" {
        for (i, (_, body)) in embedded::HELP_TOPICS.iter().enumerate() {
            if i > 0 {
                out.push(b'\n');
            }
            out.extend_from_slice(body.as_bytes());
        }
        return 0;
    }
    if let Some((_, t)) = ALIASES.iter().find(|(a, _)| a.as_bytes() == topic) {
        topic = t.as_bytes().to_vec();
    }
    let Some(body) = topic_body(&topic) else {
        if cmd.is_some() {
            return 0;
        }
        o.stderr.extend_from_slice(
            format!("rnav help: no topic {} — topics: {} (or all; or a command name)\n", quote(arg), topic_list())
                .as_bytes(),
        );
        return 2;
    };
    if cmd.is_some() {
        out.push(b'\n');
    }
    out.extend_from_slice(body.as_bytes());
    0
}

/// printCommandHelp: usage, summary, and the flags table.
fn command_help(out: &mut Vec<u8>, cmd: &Command) {
    let mut usage = format!("rnav {}", cmd.name);
    if !cmd.args.is_empty() {
        usage.push(' ');
        usage.push_str(cmd.args);
    }
    out.extend_from_slice(format!("{usage}\n\n{}\n", cmd.summary).as_bytes());
    if cmd.flags.is_empty() {
        return;
    }
    out.extend_from_slice(b"\nFlags:\n");
    let mut tw = TabWriter::new();
    for f in cmd.flags {
        let mut name = format!("--{}", f.name);
        if !f.arg.is_empty() {
            name.push(' ');
            name.push_str(f.arg);
        }
        tw.write(format!("  {name}\t{}\n", f.help).as_bytes());
    }
    out.extend_from_slice(&tw.finish());
}

/// printSurface: the usage text, by category.
pub fn surface() -> Vec<u8> {
    let mut out =
        b"rnav \xe2\x80\x94 agent-first code navigation and editing\n\nUsage: rnav <command> [args] [flags]\n".to_vec();
    let mut tw = TabWriter::new();
    for (cat, title) in [
        (Category::Read, "Read (changes nothing)"),
        (Category::Edit, "Edit (plan previews, commit applies)"),
        (Category::Meta, "Meta"),
    ] {
        tw.write(format!("\n{title}\n").as_bytes());
        for c in cmdspec::REGISTRY.iter().filter(|c| c.category == cat) {
            let mut usage = c.name.to_string();
            if !c.args.is_empty() {
                usage.push(' ');
                usage.push_str(c.args);
            }
            tw.write(format!("  {usage}\t{}\n", c.summary).as_bytes());
        }
    }
    out.extend_from_slice(&tw.finish());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(v: &[&str]) -> Vec<Vec<u8>> {
        v.iter().map(|s| s.as_bytes().to_vec()).collect()
    }

    fn native_key(args: &[Vec<u8>], from_rs: bool) -> String {
        super::native_key(args, from_rs, &|c| c == "__symdump")
    }

    #[test]
    fn keys() {
        assert_eq!(native_key(&a(&[]), false), "help");
        assert_eq!(native_key(&a(&["__symdump", "a", "b"]), false), "__symdump");
        assert_eq!(native_key(&a(&["__build-index", "a", "b"]), false), "help");
        for v in
            [&["-h"][..], &["--help"], &["help", "x"], &["orient", "--help"], &["nope", "-h"], &["nope"], &["ORIENT"]]
        {
            assert_eq!(native_key(&a(v), false), "help", "{v:?}");
        }
        assert_eq!(native_key(&a(&["version", "--help"]), false), "version");
        assert_eq!(native_key(&a(&["--version"]), false), "version");
        assert_eq!(native_key(&a(&["install", "--print"]), false), "install");
        assert_eq!(native_key(&a(&["orient", "--help", "x"]), false), "orient");
        assert_eq!(native_key(&a(&["__ensure-index"]), true), "__ensure-index");
        assert_eq!(native_key(&a(&["__ensure-index"]), false), "help");
        assert_eq!(native_key(&[vec![0xff]], false), "help");
    }

    #[test]
    fn aliases_name_topics_and_topics_are_embedded() {
        for (_, t) in ALIASES {
            assert!(topic_body(t.as_bytes()).is_some(), "{t}");
        }
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../help");
        let mut want: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok()?.strip_suffix(".md").map(str::to_string))
            .collect();
        want.sort();
        let got: Vec<&str> = embedded::HELP_TOPICS.iter().map(|(t, _)| *t).collect();
        assert_eq!(got, want);
    }

    /// main_test.go TestHelpTopicsMatchCheatsheet: every topic is named in the
    /// installed cheatsheet, every alias lands on a topic and shadows none,
    /// and the cheatsheet's topic list names only real topics.
    #[test]
    fn help_topics_match_cheatsheet() {
        let topics: Vec<&str> = embedded::HELP_TOPICS.iter().map(|(t, _)| *t).collect();
        assert!(!topics.is_empty(), "no embedded help topics");
        for t in &topics {
            assert!(AGENT_DOC.contains(t), "AGENTS.md doesn't mention help topic {t:?}");
        }
        for (alias, t) in ALIASES {
            assert!(topics.contains(t), "alias {alias:?} points at missing topic {t:?}");
            assert!(!topics.contains(alias), "alias {alias:?} shadows a real topic");
        }
        let marker = "`rnav help <topic>` — ";
        let i = AGENT_DOC.find(marker).expect("AGENTS.md lost its topic list");
        let list = &AGENT_DOC[i + marker.len()..];
        let list = &list[..list.find('.').unwrap()];
        for name in list.split(',') {
            assert!(topics.contains(&name.trim()), "AGENTS.md lists help topic {:?}, which doesn't exist", name.trim());
        }
    }

    /// TestCheatsheetCoversSurface: every read and edit command, verify, and
    /// every commit intent appear in the cheatsheet.
    #[test]
    fn cheatsheet_covers_surface() {
        for c in cmdspec::REGISTRY {
            if c.category == Category::Meta && c.name != "verify" {
                continue;
            }
            assert!(AGENT_DOC.contains(&format!("rnav {}", c.name)), "AGENTS.md never shows `rnav {}`", c.name);
        }
        for intent in ["rename", "replace", "insert", "drop", "set", "create"] {
            assert!(
                AGENT_DOC.contains(&format!("commit {intent}")) || AGENT_DOC.contains(&format!("commit\n  {intent}")),
                "AGENTS.md never shows `commit {intent}`"
            );
        }
    }

    /// TestCommandHelpListsFlags.
    #[test]
    fn command_help_lists_flags() {
        for c in cmdspec::REGISTRY {
            let mut out = Vec::new();
            command_help(&mut out, c);
            let out = String::from_utf8(out).unwrap();
            assert!(out.starts_with(&format!("rnav {}", c.name)), "{}: help starts {out:?}", c.name);
            for f in c.flags {
                assert!(out.contains(&format!("--{}", f.name)), "rnav help {} doesn't list --{}", c.name, f.name);
            }
        }
    }
}
