//! Ports of internal/codeindex/ondemand/parse_groundtruth{,2,3}_test.go: each
//! parser's raw result on a verbatim real-world file (copied to
//! testdata/groundtruth/, including langs.go, which TestGroundTruth_Go read
//! from disk), compared with the hand-verified (type, name) list.
//! The Go test files carry the per-symbol rationale in comments.

mod go_common;

use go_common::assert_syms;
use parsers::*;

macro_rules! gt {
    ($file:literal) => {
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/groundtruth/", $file))
    };
}

/// TestGroundTruth_Go (parse_groundtruth_test.go)
#[test]
fn ground_truth_go() {
    let r = go::parse_go(gt!("langs.go"));
    let want: &[(&str, &str)] = &[
        ("type", "ContainerStyle"),
        ("constant", "ContainerBrace"),
        ("constant", "ContainerIndent"),
        ("constant", "ContainerKeyword"),
        ("struct", "langConfig"),
        ("variable", "langByExt"),
        ("function", "langForFile"),
        ("function", "Supported"),
        ("function", "Parseable"),
        ("function", "FileScoped"),
        ("function", "LangMethodsOutside"),
        ("function", "LangContainer"),
        ("function", "LangContainerClose"),
        ("variable", "parsers"),
        ("function", "Parse"),
        ("function", "safeParse"),
        ("function", "LangID"),
    ];
    assert_syms(r.symbols.iter().map(|s| (s.typ, &s.name[..])), want);
}

/// TestGroundTruth_Python (parse_groundtruth_test.go)
#[test]
fn ground_truth_python() {
    let r = python::parse_python(gt!("dedupe_symint_uses.py"));
    let want: &[(&str, &str)] = &[
        ("class", "_SymExprHash"),
        ("method", "__hash__"),
        ("method", "__eq__"),
        ("class", "_SymHashingDict"),
        ("method", "__init__"),
        ("method", "__setitem__"),
        ("method", "__getitem__"),
        ("method", "__contains__"),
        ("method", "get"),
        ("method", "_wrap_to_sym_expr_hash"),
        ("function", "dedupe_symints"),
    ];
    assert_syms(r.symbols.iter().map(|s| (s.typ, &s.name[..])), want);
}

/// TestGroundTruth_Java (parse_groundtruth_test.go)
#[test]
fn ground_truth_java() {
    let r = java::parse_java(gt!("AspectJAfterThrowingAdvice.java"));
    let want: &[(&str, &str)] = &[
        ("class", "AspectJAfterThrowingAdvice"),
        ("method", "AspectJAfterThrowingAdvice"),
        ("method", "isBeforeAdvice"),
        ("method", "isAfterAdvice"),
        ("method", "setThrowingName"),
        ("method", "invoke"),
        ("method", "shouldInvokeOnThrowing"),
    ];
    assert_syms(r.symbols.iter().map(|s| (s.typ, &s.name[..])), want);
}

/// TestGroundTruth_PHP (parse_groundtruth_test.go)
#[test]
fn ground_truth_php() {
    let r = php::parse_php(gt!("BelongsToManyRelationship.php"));
    let want: &[(&str, &str)] = &[
        ("class", "BelongsToManyRelationship"),
        ("field", "factory"),
        ("field", "pivot"),
        ("field", "relationship"),
        ("function", "__construct"),
        ("function", "createFor"),
        ("function", "recycle"),
    ];
    assert_syms(r.symbols.iter().map(|s| (s.typ, &s.name[..])), want);
}

/// TestGroundTruth_Rust (parse_groundtruth_test.go)
#[test]
fn ground_truth_rust() {
    let r = rust::parse_rust(gt!("metric_atomics.rs"));
    let want: &[(&str, &str)] = &[
        ("struct", "MetricAtomicU64"),
        ("impl", "MetricAtomicU64"),
        ("function", "load"),
        ("function", "store"),
        ("function", "new"),
        ("function", "add"),
        ("function", "store"),
        ("function", "add"),
        ("function", "new"),
        ("struct", "MetricAtomicUsize"),
        ("impl", "MetricAtomicUsize"),
        ("function", "new"),
        ("function", "load"),
        ("function", "store"),
        ("function", "increment"),
        ("function", "decrement"),
    ];
    assert_syms(r.symbols.iter().map(|s| (s.typ, &s.name[..])), want);
}

/// TestGroundTruth2_Ruby (parse_groundtruth2_test.go)
#[test]
fn ground_truth2_ruby() {
    let r = ruby::parse_ruby(gt!("subscriber_map.rb"));
    let want: &[(&str, &str)] = &[
        ("module", "ActionCable"),
        ("module", "SubscriptionAdapter"),
        ("class", "SubscriberMap"),
        ("method", "initialize"),
        ("method", "add_subscriber"),
        ("method", "remove_subscriber"),
        ("method", "broadcast"),
        ("method", "add_channel"),
        ("method", "remove_channel"),
        ("method", "invoke_callback"),
    ];
    assert_syms(r.symbols.iter().map(|s| (s.typ, &s.name[..])), want);
}

/// TestGroundTruth2_TypeScript (parse_groundtruth2_test.go)
#[test]
fn ground_truth2_type_script() {
    let r = ts::parse_ts(gt!("partialCommandDetectionCapability.ts"));
    let want: &[(&str, &str)] = &[
        ("enum", "Constants"),
        ("class", "PartialCommandDetectionCapability"),
        ("method", "commands"),
        ("method", "constructor"),
        ("method", "_onData"),
        ("method", "_onEnter"),
        ("method", "_clearCommandsInViewport"),
    ];
    assert_syms(r.symbols.iter().map(|s| (s.typ, &s.name[..])), want);
}

/// TestGroundTruth2_C (parse_groundtruth2_test.go)
#[test]
fn ground_truth2_c() {
    let r = cpp::parse_cpp(gt!("timekeeping_internal.h"));
    let want: &[(&str, &str)] = &[
        ("constant", "_TIMEKEEPING_INTERNAL_H"),
        ("function", "DECLARE_PER_CPU"),
        ("function", "timekeeping_inc_mg_floor_swaps"),
        ("function", "tk_debug_account_sleep_time"),
        ("constant", "tk_debug_account_sleep_time"),
        ("function", "timekeeping_inc_mg_floor_swaps"),
        ("function", "clocksource_delta"),
        ("function", "timekeeper_lock_irqsave"),
        ("function", "timekeeper_unlock_irqrestore"),
        ("function", "ktime_get_ntp_seconds"),
    ];
    assert_syms(r.symbols.iter().map(|s| (s.typ, &s.name[..])), want);
}

/// TestGroundTruth2_CSharp (parse_groundtruth2_test.go)
#[test]
fn ground_truth2_csharp() {
    let r = csharp::parse_csharp(gt!("XmlLocation.cs"));
    let want: &[(&str, &str)] = &[
        ("class", "Microsoft.CodeAnalysis"),
        ("class", "XmlLocation"),
        ("method", "XmlLocation"),
        ("method", "Create"),
        ("method", "Create"),
        ("method", "Kind"),
        ("method", "GetLineSpan"),
        ("method", "Equals"),
        ("method", "Equals"),
        ("method", "GetHashCode"),
    ];
    assert_syms(r.symbols.iter().map(|s| (s.typ, &s.name[..])), want);
}

/// TestGroundTruth2_Kotlin (parse_groundtruth2_test.go)
#[test]
fn ground_truth2_kotlin() {
    let r = kotlin::parse_kotlin(gt!("ClassNameCollectionClassBuilderFactory.kt"));
    let want: &[(&str, &str)] = &[
        ("class", "ClassNameCollectionClassBuilderFactory"),
        ("function", "handleClashingNames"),
        ("function", "newClassBuilder"),
        ("class", "ClassNameCollectionClassBuilder"),
        ("field", "classCreatedFor"),
        ("field", "_delegate"),
        ("function", "getDelegate"),
        ("function", "defineClass"),
        ("function", "done"),
    ];
    assert_syms(r.symbols.iter().map(|s| (s.typ, &s.name[..])), want);
}

/// TestGroundTruth2_Swift (parse_groundtruth2_test.go)
#[test]
fn ground_truth2_swift() {
    let r = swift::parse_swift(gt!("ErrorSource.swift"));
    let want: &[(&str, &str)] = &[
        ("class", "ErrorSource"),
        ("field", "file"),
        ("field", "function"),
        ("field", "line"),
        ("field", "column"),
        ("field", "range"),
        ("method", "init"),
        ("impl", "ErrorSource"),
        ("function", "capture"),
    ];
    assert_syms(r.symbols.iter().map(|s| (s.typ, &s.name[..])), want);
}

/// TestGroundTruth3_Lua (parse_groundtruth3_test.go)
#[test]
fn ground_truth3_lua() {
    let r = lua::parse_lua(gt!("coxpcall.lua"));
    let want: &[(&str, &str)] = &[
        ("function", "isCoroutineSafe"),
        ("function", "handleReturnValue"),
        ("function", "performResume"),
        ("function", "id"),
        ("function", "coxpcall"),
        ("function", "corunning"),
        ("function", "copcall"),
    ];
    assert_syms(r.symbols.iter().map(|s| (s.typ, &s.name[..])), want);
    let imps: Vec<String> = r.imports.iter().map(|i| String::from_utf8_lossy(&i.path).into_owned()).collect();
    assert_eq!(imps, [] as [&str; 0]);
}

/// TestGroundTruth3_Zig (parse_groundtruth3_test.go)
#[test]
fn ground_truth3_zig() {
    let r = zig::parse_zig(gt!("buf_set.zig"));
    let want: &[(&str, &str)] = &[
        ("constant", "std"),
        ("constant", "StringHashMap"),
        ("constant", "mem"),
        ("constant", "Allocator"),
        ("constant", "testing"),
        ("struct", "BufSet"),
        ("function", "init"),
        ("function", "deinit"),
        ("function", "insert"),
        ("function", "contains"),
        ("function", "remove"),
        ("function", "count"),
        ("function", "iterator"),
        ("function", "allocator"),
        ("function", "cloneWithAllocator"),
        ("function", "clone"),
        ("function", "free"),
        ("function", "copy"),
        ("function", "clone with arena"),
    ];
    assert_syms(r.symbols.iter().map(|s| (s.typ, &s.name[..])), want);
    let imps: Vec<String> = r.imports.iter().map(|i| String::from_utf8_lossy(&i.path).into_owned()).collect();
    assert_eq!(imps, ["std.zig", "mem.zig"] as [&str; 2]);
}
