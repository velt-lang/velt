//! Where lowering itself throws an error, or reports one as uncaught: each call of an entry point
//! in its sources, by the function it is in, with what the solver of "may this function throw"
//! (lower/can_throw/) counts for it. An operation it doesn't count is an ICE in a program that
//! reaches it ("throws, which can_throw did not find"), and one that is reported here though a
//! `catch` could take it is lost without a word: this list makes a new site fail in the unit tests,
//! in every build, before a program no golden covers reaches it. A site that is gone fails too.

use std::collections::BTreeSet;
use std::path::Path;

/// The calls that throw, or say that nobody can catch.
const ENTRIES: &[&str] = &[
    ".call_def(",
    ".call_hook(",
    ".call_type_error(",
    ".emit_fault(",
    ".emit_thrown(",
    ".fault_type_error(",
    ".finish_call(",
    ".no_text_error(",
    ".raise_close_error(",
    ".route_error(",
    ".text_threw(",
    ".throw_cast_error(",
    ".throw_made_type_error(",
    ".throw_text_by(",
    ".throw_type_error(",
    ".throw_type_error_key(",
    ".throw_type_error_text(",
    "push_scope(ScopeKind::Uncaught)",
];

/// Why no error is lost at a site.
enum Cover {
    /// can_throw/scan.rs counts the operation, where it has this text.
    Scan(&'static str),
    /// velt_sema marks the operation (`Program::throwing_ops`), which the scan reads.
    Marked,
    /// A part of other sites here, which are covered themselves.
    Helper,
    /// Glue that hands the error to its caller (any_threw.rs, `Glue::AnyUnboxTry`), or a function
    /// made with the error type of the one it stands for.
    Handed,
    /// It throws nothing: why.
    Nothing(&'static str),
    /// The error is uncaught: why nobody could take it.
    Ends(&'static str),
}
use Cover::{Ends, Handed, Helper, Marked, Nothing, Scan};

/// What is done with an `any` may run any code, or refuse.
const OF_ANY: Cover = Scan("What is done with an `any` may run any code");
/// The text of a value that may have none: a symbol, a record without a prototype. Where a type
/// parameter's has none, its instance is found to throw (any_not_fn.rs `no_text_error`).
const NO_TEXT: Cover = Scan("refused(p, types, t)");
/// The text of an object.
const TEXT: Cover = Scan("Source::Text");

/// `(file, function, entry, cover)` for every call of an entry.
const SITES: &[(&str, &str, &str, Cover)] = &[
    ("adt.rs", "new_object", ".call_def(", Scan("E::New {")),
    (
        "any_eq.rs",
        "any_loose_object",
        ".emit_fault(",
        Scan("I::AnyLooseEq | I::LooseEq"),
    ),
    (
        "any_errors.rs",
        "cast_failed_text",
        ".throw_type_error(",
        OF_ANY,
    ),
    (
        "any_errors.rs",
        "cast_failed_boxed",
        ".throw_cast_error(",
        OF_ANY,
    ),
    (
        "any_errors.rs",
        "cast_failed_with",
        ".throw_type_error_text(",
        OF_ANY,
    ),
    (
        "any_errors.rs",
        "throw_cast_error",
        ".throw_type_error_text(",
        OF_ANY,
    ),
    ("any_glue.rs", "any_apply_value", ".finish_call(", Handed),
    (
        "any_glue.rs",
        "any_apply_value",
        "push_scope(ScopeKind::Uncaught)",
        Ends("a slot of a program whose calls through `any` throw nothing"),
    ),
    ("any_not_fn.rs", "call_type_error", ".finish_call(", Helper),
    (
        "any_not_fn.rs",
        "class_call_check",
        ".throw_text_by(",
        OF_ANY,
    ),
    (
        "any_not_fn.rs",
        "fault_type_error",
        ".throw_type_error(",
        Helper,
    ),
    (
        "any_not_fn.rs",
        "no_text_error",
        ".fault_type_error(",
        Helper,
    ),
    (
        "any_not_fn.rs",
        "not_fn_error",
        ".throw_type_error(",
        OF_ANY,
    ),
    (
        "any_not_fn.rs",
        "throw_made_type_error",
        ".call_type_error(",
        Helper,
    ),
    ("any_not_fn.rs", "throw_text_by", ".finish_call(", Helper),
    (
        "any_not_fn.rs",
        "throw_type_error",
        ".call_type_error(",
        Helper,
    ),
    (
        "any_not_fn.rs",
        "throw_type_error_key",
        ".call_type_error(",
        Helper,
    ),
    (
        "any_not_fn.rs",
        "throw_type_error_text",
        ".throw_text_by(",
        Helper,
    ),
    (
        "any_not_fn.rs",
        "throw_type_error_text",
        ".call_type_error(",
        Helper,
    ),
    (
        "async_fn/generator.rs",
        "gen_return",
        "push_scope(ScopeKind::Uncaught)",
        Ends("a dropped generator's error, as what the dispose of any dropped object throws"),
    ),
    (
        "module_slot.rs",
        "init_slot",
        "push_scope(ScopeKind::Uncaught)",
        Ends("the first value of a module's state, made before `main`"),
    ),
    (
        "any_nullish.rs",
        "any_nullish_check_as",
        ".throw_type_error_key(",
        OF_ANY,
    ),
    (
        "any_number.rs",
        "any_number_other",
        ".fault_type_error(",
        OF_ANY,
    ),
    (
        "any_proto_key.rs",
        "refuse_any",
        ".throw_type_error(",
        OF_ANY,
    ),
    (
        "any_proto_key.rs",
        "throw_in_primitive",
        ".call_type_error(",
        OF_ANY,
    ),
    (
        "any_proto_key.rs",
        "throw_refused_key",
        ".throw_type_error_key(",
        OF_ANY,
    ),
    (
        "any_record_misfit.rs",
        "view_misfit",
        ".throw_type_error_text(",
        Scan("I::RecordViewSet | I::RecordViewDelete"),
    ),
    (
        "any_reflect_asked.rs",
        "reflect_hook",
        ".call_hook(",
        Handed,
    ),
    (
        "any_set_site.rs",
        "throw_write_refused",
        ".finish_call(",
        OF_ANY,
    ),
    (
        "any_set_site.rs",
        "type_error_with_key",
        ".throw_type_error_key(",
        OF_ANY,
    ),
    ("any_set_site.rs", "not_added", ".throw_type_error(", OF_ANY),
    ("any_threw.rs", "any_threw_check", ".route_error(", OF_ANY),
    (
        "any_unbox_slow.rs",
        "any_unbox_try_call",
        ".throw_type_error_text(",
        OF_ANY,
    ),
    (
        "any_view.rs",
        "view_call_error",
        ".throw_type_error(",
        OF_ANY,
    ),
    (
        "array_view/past.rs",
        "view_call",
        ".route_error(",
        Scan("fn viewed_array"),
    ),
    (
        "array_view_ops.rs",
        "view_sort_branch",
        ".emit_thrown(",
        Scan("fn viewed_array"),
    ),
    (
        "async_fn/all.rs",
        "reject_if_err",
        ".route_error(",
        Scan("fn awaited"),
    ),
    (
        "async_fn/gen_close.rs",
        "raise_close_error",
        ".route_error(",
        Helper,
    ),
    (
        "async_fn/gen_object.rs",
        "gen_new_call",
        ".finish_call(",
        Nothing("a call of a generator runs none of its body"),
    ),
    (
        "async_fn/gen_send.rs",
        "thrown_here",
        ".route_error(",
        Nothing(
            "a `catch` of the generator takes it; without one the caller of `throw()` throws it",
        ),
    ),
    (
        "async_fn/generator.rs",
        "agen_close",
        ".raise_close_error(",
        Scan("fn generator"),
    ),
    (
        "async_fn/generator.rs",
        "agen_close",
        "push_scope(ScopeKind::Uncaught)",
        Ends("an error type for each function: std's `return()` has none"),
    ),
    (
        "async_fn/generator.rs",
        "gen_result",
        ".route_error(",
        Scan("fn generator"),
    ),
    (
        "async_fn/generator.rs",
        "gen_return",
        ".raise_close_error(",
        Scan("fn generator"),
    ),
    (
        "async_fn/sync.rs",
        "lock_call",
        ".finish_call(",
        Scan("fn called"),
    ),
    (
        "async_fn/sync.rs",
        "lock_call",
        ".route_error(",
        Scan("fn called"),
    ),
    (
        "async_fn/sync.rs",
        "mutex_with",
        ".finish_call(",
        Scan("fn called"),
    ),
    (
        "attempt.rs",
        "call_plain_body",
        "push_scope(ScopeKind::Uncaught)",
        Ends("a function called as one that throws nothing (`CanThrow::plain`)"),
    ),
    (
        "bigint_eq.rs",
        "bigint_hash_by",
        ".call_def(",
        Scan("const NO_PROXY"),
    ),
    (
        "bigint_eq.rs",
        "bigint_same",
        ".call_def(",
        Scan("const NO_PROXY"),
    ),
    (
        "bigint_eq.rs",
        "bigint_truthy",
        ".call_def(",
        Scan("const NO_PROXY"),
    ),
    ("c_call.rs", "c_call", ".call_def(", Scan("const NO_PROXY")),
    ("c_handles.rs", "enter_handles", ".call_def(", Marked),
    ("c_handles.rs", "leave_handles", ".call_def(", Marked),
    ("call.rs", "call_def", ".finish_call(", Helper),
    (
        "call.rs",
        "call_expr",
        ".call_def(",
        Scan("Callee::Def(d, targs) =>"),
    ),
    ("call.rs", "check_result", ".route_error(", Helper),
    (
        "call.rs",
        "extern_call",
        ".finish_call(",
        Nothing("a C function throws no error"),
    ),
    (
        "callee.rs",
        "call_code",
        ".finish_call(",
        Scan("Callee::Virtual { slot } =>"),
    ),
    (
        "callee.rs",
        "call_entry_at",
        ".finish_call(",
        Scan("Callee::Indirect(f) =>"),
    ),
    (
        "ctor_init.rs",
        "new_inits",
        ".finish_call(",
        Scan("Source::Inits"),
    ),
    ("errors.rs", "throw", ".route_error(", Scan("E::Throw(x)")),
    (
        "errors.rs",
        "throw_fault",
        ".route_error(",
        Scan("E::Throw(x)"),
    ),
    (
        "extra_members.rs",
        "uses_this_check",
        ".throw_type_error(",
        OF_ANY,
    ),
    (
        "fault_variants.rs",
        "fault_variant_call",
        ".call_def(",
        Scan("Callee::Def(d, targs) =>"),
    ),
    (
        "fn_shapes.rs",
        "arrow_default_body",
        "push_scope(ScopeKind::Uncaught)",
        Ends("the default of a parameter made for a caller that has no error type"),
    ),
    (
        "frozen_mark.rs",
        "fault_as",
        "push_scope(ScopeKind::Uncaught)",
        Ends("an error type for each function: a fault leaves none"),
    ),
    (
        "frozen_mark.rs",
        "type_error_key_fault",
        ".throw_type_error_key(",
        Marked,
    ),
    (
        "glue/drop.rs",
        "dispose_hook_call",
        ".finish_call(",
        Ends("a drop has nobody to throw to"),
    ),
    (
        "glue/drop.rs",
        "dispose_hook_call",
        "push_scope(ScopeKind::Uncaught)",
        Ends("a drop has nobody to throw to"),
    ),
    (
        "glue/format_inspect.rs",
        "format_inspect",
        ".call_hook(",
        Ends("what prints a value has nobody to throw to"),
    ),
    ("glue/thunk.rs", "adapt_errors", ".finish_call(", Handed),
    (
        "hook_calls/errors.rs",
        "emit_fault",
        ".emit_thrown(",
        Helper,
    ),
    (
        "hook_calls/errors.rs",
        "emit_thrown",
        ".finish_call(",
        Helper,
    ),
    ("hooks.rs", "call_hook", ".finish_call(", Helper),
    (
        "hooks.rs",
        "call_hook",
        "push_scope(ScopeKind::Uncaught)",
        Ends("glue, which has nobody to throw to"),
    ),
    ("hooks.rs", "push_sub_to_string", ".text_threw(", TEXT),
    ("hooks.rs", "push_value_of", ".call_hook(", TEXT),
    (
        "intrinsics.rs",
        "intrinsic",
        ".throw_made_type_error(",
        Scan("panic_leaves"),
    ),
    (
        "intrinsics.rs",
        "intrinsic",
        ".throw_type_error(",
        Scan("panic_leaves"),
    ),
    ("js_string.rs", "push_any_text", ".emit_fault(", TEXT),
    (
        "js_string.rs",
        "push_object_tag",
        ".no_text_error(",
        NO_TEXT,
    ),
    ("js_string.rs", "push_to_string", ".call_hook(", TEXT),
    ("json.rs", "json_std_call", ".call_def(", Handed),
    (
        "live_tags.rs",
        "no_live_member",
        ".throw_type_error(",
        Scan("self.asks_tag(scrutinee.ty)"),
    ),
    (
        "proxy_call.rs",
        "proxy_field_call",
        ".finish_call(",
        Nothing("a method that throws has a call of its own (proxy_member_call.rs)"),
    ),
    (
        "proxy_getter.rs",
        "accessor_entry_call",
        ".finish_call(",
        Scan("fn viewed"),
    ),
    (
        "proxy_getter.rs",
        "proxy_accessor_call",
        ".call_def(",
        Scan("fn viewed"),
    ),
    (
        "proxy_member_call.rs",
        "proxy_call_to",
        ".route_error(",
        Marked,
    ),
    (
        "proxy_routed.rs",
        "proxy_get_try",
        ".route_error(",
        Scan("fn viewed"),
    ),
    (
        "proxy_throws.rs",
        "finish_ready_call",
        ".finish_call(",
        Helper,
    ),
    (
        "proxy_throws.rs",
        "finish_ready_call",
        "push_scope(ScopeKind::Uncaught)",
        Ends("glue, or a function found to throw nothing (`say_uncaught`)"),
    ),
    (
        "proxy_throws.rs",
        "panic_on_error",
        ".finish_call(",
        Ends("a `TypeError` where nobody can catch"),
    ),
    (
        "proxy_throws.rs",
        "proxy_direct_call",
        ".finish_call(",
        Scan("fn viewed"),
    ),
    (
        "proxy_throws.rs",
        "proxy_set_refused",
        ".throw_type_error_key(",
        Marked,
    ),
    (
        "record_view.rs",
        "record_view_intrinsic",
        ".emit_thrown(",
        Scan("I::RecordViewGet | I::RecordViewSync | I::RecordViewSet"),
    ),
    (
        "record_view.rs",
        "view_resync",
        ".emit_thrown(",
        Scan("I::RecordViewGet | I::RecordViewSync | I::RecordViewSet"),
    ),
    (
        "shape/glue.rs",
        "shape_any_to",
        ".route_error(",
        Scan("What is done with an `any` may run any code"),
    ),
    (
        "spread_source.rs",
        "spread_copy",
        ".route_error(",
        Scan("fn viewed"),
    ),
    (
        "record_view_caught.rs",
        "record_view_caught",
        ".emit_thrown(",
        Scan("I::RecordViewGet | I::RecordViewSync | I::RecordViewSet"),
    ),
    (
        "spread_object.rs",
        "key_record",
        ".call_def(",
        Scan("I::KeyRead | I::KeyWrite"),
    ),
    ("template.rs", "push_js_element", ".no_text_error(", NO_TEXT),
    ("template/js_list.rs", "push_js_array", ".text_threw(", TEXT),
    (
        "template/symbol_text.rs",
        "push_implicit_text",
        ".no_text_error(",
        NO_TEXT,
    ),
    ("text_errors.rs", "text_threw", ".route_error(", Helper),
    (
        "text_errors.rs",
        "text_threw",
        "push_scope(ScopeKind::Uncaught)",
        Ends("glue, which has nobody to throw to"),
    ),
];

/// Every `.rs` file under `dir`, with its path relative to `root`.
fn files(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).expect("lowering's sources") {
        let path = entry.expect("a directory entry").path();
        if path.is_dir() {
            files(root, &path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let rel = path.strip_prefix(root).expect("under lower/");
            let rel = rel.to_string_lossy().replace('\\', "/");
            out.push((rel, std::fs::read_to_string(&path).expect("a source file")));
        }
    }
}

/// The name of a function a line declares, if it declares one.
fn declared_fn(line: &str) -> Option<&str> {
    let rest = &line[line.find("fn ")? + 3..];
    let end = rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
    (end > 0 && matches!(rest.as_bytes()[end], b'(' | b'<')).then(|| &rest[..end])
}

#[test]
fn every_site_that_throws_is_listed_with_what_counts_it() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lower");
    let mut srcs = vec![];
    files(&root, &root, &mut srcs);
    let mut found = BTreeSet::new();
    for (file, src) in &srcs {
        let mut current = "";
        for line in src.lines() {
            if let Some(f) = declared_fn(line) {
                current = f;
            }
            if line.trim_start().starts_with("//") {
                continue;
            }
            let line = line.replace("super::ScopeKind", "ScopeKind");
            for entry in ENTRIES.iter().filter(|e| line.contains(**e)) {
                found.insert((file.as_str(), current, *entry));
            }
        }
    }
    let listed: BTreeSet<_> = SITES.iter().map(|&(f, func, e, _)| (f, func, e)).collect();
    let new: Vec<_> = found.difference(&listed).collect();
    assert!(
        new.is_empty(),
        "lowering throws, or reports an error as uncaught, in a place this list doesn't have: make \
         can_throw/scan.rs count the operation that reaches it, then list it here:\n{new:#?}"
    );
    let gone: Vec<_> = listed.difference(&found).collect();
    assert!(
        gone.is_empty(),
        "listed sites lowering no longer has:\n{gone:#?}"
    );
}

#[test]
fn what_the_list_says_counts_a_site_is_in_the_scan() {
    let scan = [
        include_str!("../lower/can_throw/scan.rs"),
        include_str!("../lower/can_throw/texts.rs"),
        include_str!("../lower/can_throw/read_generators.rs"),
    ];
    for (file, func, entry, cover) in SITES {
        match cover {
            Scan(text) => assert!(
                scan.iter().any(|s| s.contains(text)),
                "can_throw/scan.rs has no `{text}`, which counts {entry} in {file} `{func}`"
            ),
            Nothing(why) | Ends(why) => assert!(!why.is_empty(), "{file} `{func}`"),
            Marked | Helper | Handed => {}
        }
    }
}
