//! Queries for editors (docs/internals/contracts/sema_ide.md): [`check_for_ide`] checks a program like
//! [`crate::check`] — every body, even after errors, and without requiring `main` — while
//! recording side tables ([`record`]) of what each name denotes, the type of each expression and
//! where each local is visible. The resulting [`Analysis`] owns everything it needs, so the
//! queries (definition, type, scope, members, references) are plain lookups. Tools that reason
//! about types (lints) use the structured type query of [`types`] ([`Analysis::type_of`]).

mod defref;
mod display;
mod effects;
mod members;
pub(crate) mod record;
mod shift;
mod snapshot;
mod types;

use rustc_hash::FxHashMap;
use std::sync::OnceLock;

use velt_common::{Diagnostic, Diagnostics, FileId, Span};

use crate::hir::TyId;
use crate::SourceModule;

pub use defref::{DefKind, DefRef};
pub(crate) use display::named_param;
pub use effects::Mutation;
pub use shift::Shift;
pub use types::{FieldView, LiteralKind, NamedKind, NamedType, TypeRef, TypeView};

/// The intrinsic tags of a JSX runtime: `(tag, field definition, attribute type)`, shared by the
/// files using that runtime.
type JsxTags = std::sync::Arc<[(String, DefRef, String)]>;

/// What a name denotes, the type of each expression, and the visible names — for one program.
pub struct Analysis {
    diagnostics: Diagnostics,
    /// Name uses and declarations → definition.
    refs: Vec<(Span, DefRef)>,
    /// Checked expressions and declared locals → type (display context index).
    types: Vec<(Span, TyId, u32)>,
    /// Generic parameter names per display context.
    contexts: Vec<Vec<String>>,
    /// Locals: file, visible range, name, definition.
    locals: Vec<(FileId, u32, u32, String, DefRef)>,
    /// Items declared inside blocks: file, visible range, name, definition.
    nested: Vec<(FileId, u32, u32, String, DefRef)>,
    /// Per module: its own items and imports.
    module_items: Vec<Vec<(String, DefRef)>>,
    /// Exported prelude items (visible everywhere).
    prelude: Vec<(String, DefRef)>,
    /// Module index of each file.
    files: FxHashMap<FileId, usize>,
    /// Type of each local / constant / field definition (by declaration span).
    def_types: FxHashMap<Span, (TyId, u32)>,
    /// Per file with a JSX runtime: its intrinsic tags.
    jsx_tags: FxHashMap<FileId, JsxTags>,
    /// Per file: the fields of its JSX runtime's `JSX.IntrinsicAttributes` besides `key`.
    jsx_common: FxHashMap<FileId, JsxTags>,
    /// Inferred throws and mutation of each named function (by declaring identifier).
    effects: FxHashMap<Span, effects::Effects>,
    names: display::Names,
    members: members::Members,
    /// Exact span → first index in `types`, built on the first [`Analysis::type_of`].
    type_index: OnceLock<FxHashMap<Span, usize>>,
    /// Exact span → first index in `refs`, built on the first [`Analysis::def_of`].
    ref_index: OnceLock<FxHashMap<Span, usize>>,
    /// The std modules the check refused after serving them ([`Analysis::late_refused`]).
    late_refused: Vec<String>,
    /// [`Analysis::asked_generators`].
    asked: Vec<crate::generated::Asked>,
}

/// Check `modules` for an editor: like [`crate::check`], but errors never stop other items from
/// being checked, `modules[root]` need not define `main`, and no HIR is built.
///
/// With `load` (`crate::LoadFn`), the std modules the program's code needs but the program did not
/// load are added as they are in `velt check`, and std's bodies nothing reaches aren't checked, so
/// that no query answers in them, unless `modules[root]` is one of std's. Without, such a module stays out, as with a std root
/// that lacks it: its hooks are not checked, and the program's own code is analysed as with them.
/// `velt check`'s lint rules and `--ts-compat` call it so, on a program loaded with std on demand,
/// since they read only the program's own code.
pub fn check_for_ide(
    modules: &[SourceModule],
    root: usize,
    load: Option<&crate::LoadFn>,
) -> Analysis {
    use velt_common::give_up;
    let token = give_up::token();
    std::thread::scope(|s| {
        let check = || check_on_current_thread(modules, root, load, crate::SEMA_STACK_BUDGET);
        let spawned = std::thread::Builder::new()
            .name("velt-sema-ide".into())
            .stack_size(crate::SEMA_STACK_BYTES)
            .spawn_scoped(s, move || give_up::go_on(token, check));
        match spawned {
            Ok(handle) => handle
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            Err(_) => check_on_current_thread(modules, root, load, crate::FALLBACK_STACK_BUDGET),
        }
    })
}

fn check_on_current_thread(
    modules: &[SourceModule],
    root: usize,
    load: Option<&crate::LoadFn>,
    stack_budget: usize,
) -> Analysis {
    let kept = crate::StdLoads::default();
    let loads = load.map(|run| crate::Loads {
        run,
        kept: &kept,
        prebuilt: None,
        entries: None,
        serves: true,
        entry_facts: None,
        // The editor asks what a body holds: it checks them.
        known: None,
        same: None,
        std_before: &[],
    });
    // `VELT_SEMA_TIMINGS`: as a check of a build says.
    crate::timings::start();
    // As in `crate::check_with`: script variables module state refused move into `main`.
    let mut analysis = crate::script_locals::check(modules, root, |m| {
        crate::class_views::check(m, |m| {
            let (analysis, _, refused) = analyze(m, root, loads, stack_budget);
            (analysis, refused)
        })
    });
    analysis.late_refused = kept.take_late_refused();
    crate::timings::finish();
    analysis
}

/// The analysis, whether the program was checked again with held closures sharing, and the
/// script variables module state refused (`script_locals`).
fn analyze(
    modules: &[SourceModule],
    root: usize,
    loads: Option<crate::Loads>,
    stack_budget: usize,
) -> (Analysis, bool, crate::script_locals::Refused) {
    // The program `velt check` checks.
    let rewritten = crate::source_rewrites::of(modules, root, None);
    let input = modules;
    let modules = rewritten.modules(input);
    // The array literals that keep their literal types (`crate::body::kept_literals`).
    let kept = std::cell::RefCell::new(crate::body::kept_literals::Kept::default());
    let strict_catches = std::cell::Cell::new(false);
    let no_fn_keeps = std::cell::Cell::new(false);
    // The types of the class fields without one (`crate::field_inference`).
    let fields = std::cell::RefCell::new(crate::field_inference::Found::default());
    let begun = crate::timings::Rounds::default();
    // Why the round that comes is made (`VELT_SEMA_TIMINGS`).
    let why = std::cell::Cell::new("round: editor: first");
    let one_cx = |held_borrows: bool, seeds: &crate::throws::FnTypeSeeds, last: bool| {
        begun.start(why.get());
        let mut cx = crate::ctx::Ctx::new(modules, root.min(modules.len().saturating_sub(1)));
        cx.fn_sites = crate::throws::FnSites::new(seeds.clone(), last);
        cx.stack_budget = stack_budget;
        cx.held_borrows = held_borrows;
        // With a load callback std is checked as in `velt check`: the bodies that are reached, and
        // nothing that lowering alone needs. Not where the document is one of std's own files,
        // whose every body is checked.
        cx.lazy.on = loads.is_some() && cx.lazy.on;
        cx.lazy.check_all = loads.is_none() || modules.get(root).is_some_and(|m| m.is_std);
        cx.lazy.check_only = !cx.lazy.check_all;
        cx.loads = loads;
        rewritten.install(&mut cx, None);
        rewritten.note_diags(&mut cx);
        crate::body::kept_literals::assume(&mut cx, &kept.borrow());
        crate::body::expr::catch_as_written::assume(&mut cx, strict_catches.get());
        crate::kept_consts::assume(&mut cx, no_fn_keeps.get());
        crate::field_inference::assume(&mut cx, &fields.borrow());
        cx.ide = Some(Box::default());
        if !modules.is_empty() {
            crate::analyze_bodies(&mut cx);
            crate::global_this::drop_site_errors(&mut cx);
        }
        rewritten.check_overloads(&mut cx);
        crate::std_load::report_added(&mut cx);
        cx
    };
    let new_cx = |held_borrows: bool, seeds: &crate::throws::FnTypeSeeds, last: bool| loop {
        let mut cx = one_cx(held_borrows, seeds, last);
        // It stopped once collected, and starts over with the types it found.
        match crate::field_inference::next(&mut cx) {
            Some(found) => {
                why.set("round: editor: field types");
                *fields.borrow_mut() = found;
            }
            None => break cx,
        }
    };
    // As in `crate::check_with`: the error types of function types written without `throws`.
    let mut seeds = crate::rounds::first_seeds(false);
    let mut cx = new_cx(true, &seeds, false);
    if let Some(s) = cx.checked_again(!cx.diags.is_empty() && !cx.only_settled_errors()) {
        seeds = s;
        why.set("round: editor: doubted errors");
        cx = new_cx(true, &seeds, false);
    }
    // As in `crate::check_with`: borrowing in held closures never rejects a program.
    let (mut rounds, mut retried) = (0, false);
    let mut before_kept: Option<(crate::ctx::Ctx, bool)> = None;
    let mut retries = crate::body::kept_literals::retries::Retries::default();
    let (mut strict, mut no_keeps) = (false, false);
    loop {
        if let Some(grown) = cx.fn_sites.grown() {
            rounds += 1;
            seeds = grown;
            why.set("round: editor: thrown by function types");
            cx = new_cx(!retried, &seeds, rounds == crate::FN_SITE_ROUNDS);
        } else if !retried && crate::retry_sharing(&cx) {
            retried = true;
            why.set("round: editor: captures shared");
            cx = new_cx(false, &seeds, rounds == crate::FN_SITE_ROUNDS);
        } else if before_kept.is_none() && cx.only_settled_errors() {
            break;
        } else if crate::kept_consts::retry(&cx, &mut no_keeps) {
            no_fn_keeps.set(true);
            why.set("round: editor: no kept constants");
            (seeds, rounds, retried) = (crate::rounds::first_seeds(false), 0, false);
            cx = new_cx(true, &seeds, false);
        } else if crate::body::expr::catch_as_written::retry(&cx, &mut strict) {
            strict_catches.set(true);
            why.set("round: editor: strict catches");
            (seeds, rounds, retried) = (crate::rounds::first_seeds(false), 0, false);
            cx = new_cx(true, &seeds, false);
        } else if let Some(s) = cx.without_any_calls().or_else(|| cx.without_proxy_fields()) {
            (seeds, rounds, retried) = (s, 0, false);
            why.set("round: editor: without any calls or proxy fields");
            cx = new_cx(true, &seeds, false);
        } else {
            if crate::error_count(&cx) == 0 {
                break;
            }
            let next = retries.next(&mut cx);
            // It has errors the check before it hadn't: that one, without what it assumed.
            if let Some((c, r)) = before_kept.take() {
                if !crate::body::kept_literals::only_fewer(&c.diags, &cx.diags) {
                    (cx, retried) = (c, r);
                }
            }
            let Some((_, k)) = next else {
                break;
            };
            *kept.borrow_mut() = k;
            why.set("round: editor: kept literals");
            let c = new_cx(!retried, &seeds, rounds == crate::FN_SITE_ROUNDS);
            before_kept = Some((std::mem::replace(&mut cx, c), retried));
        }
    }
    let refused = crate::script_locals::refused(&cx, root);
    if let Some(c) = &rewritten.copied {
        let renamed = c.renamed.iter().cloned().collect();
        crate::param_copies::source_names(&mut cx.diags, &renamed);
    }
    if rewritten.merged.is_some() {
        snapshot::name_later_parts(&mut cx, rewritten.before_merge(input));
    }
    // What the last passes demand too, which `velt check` asks for only without an error.
    let errors = cx.diags.iter().any(|d| d.is_error());
    if !errors {
        crate::generated::phase::note_asked(&mut cx);
    }
    let asked = std::mem::take(&mut cx.gen.asked);
    let mut analysis = snapshot::build(cx);
    analysis.asked = asked;
    (analysis, retried, refused)
}

/// A span contains an offset when the offset is inside it or right after its end (a cursor
/// just past an identifier still names it).
fn covers(s: Span, file: FileId, offset: u32) -> bool {
    s.file == file && s.lo <= offset && offset <= s.hi
}

/// The innermost (shortest) of `spans` that covers the offset.
fn innermost(spans: impl Iterator<Item = Span>, file: FileId, offset: u32) -> Option<Span> {
    spans
        .filter(|s| covers(*s, file, offset))
        .min_by_key(|s| (s.hi - s.lo, u32::MAX - s.lo))
}

impl Analysis {
    /// Every diagnostic of the program (all modules), warnings included.
    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    /// What the program asks its source generators for (`JSON.parse<T>`), sorted: where it asks for
    /// something, `velt check` may find more than this check, which runs none.
    pub fn asked_generators(&self) -> &[crate::generated::Asked] {
        &self.asked
    }

    /// The std modules the check refused after they were served (velt_sema
    /// `collect::vector_extends`: a vector method that would answer a lookup checked before it).
    /// The check stopped there; check again with them loaded up front, as `velt check` does.
    pub fn late_refused(&self) -> &[String] {
        &self.late_refused
    }

    /// The definition the name at `offset` of `file` denotes (a use or the declaration itself).
    pub fn def_at(&self, file: FileId, offset: u32) -> Option<DefRef> {
        // Not the function the parser makes of a script's statements, whose name is empty and stands
        // where the first of them begins, perhaps with a name.
        let written = self.refs.iter().map(|(s, _)| *s).filter(|s| s.lo < s.hi);
        self.def_of(innermost(written, file, offset)?)
    }

    /// The definition the name whose span is exactly `span` denotes (a use or the declaration
    /// itself); `None` when no name with that span was recorded. Where several were, the one
    /// declared there wins, then the first recorded, as with [`Analysis::def_at`].
    pub fn def_of(&self, span: Span) -> Option<DefRef> {
        let index = self.ref_index.get_or_init(|| {
            let mut index =
                FxHashMap::with_capacity_and_hasher(self.refs.len(), Default::default());
            for (i, (s, _)) in self.refs.iter().enumerate() {
                index.entry(*s).or_insert(i);
            }
            // What is declared there comes before what the check calls to make its value, which has a
            // name of its own (`restAny` for the `...rest` of an `any`).
            for (i, (s, d)) in self.refs.iter().enumerate() {
                let first = &self.refs[index[s]].1;
                if d.span == *s && d.kind == DefKind::Local && first.name != d.name {
                    index.insert(*s, i);
                }
            }
            index
        });
        self.refs.get(*index.get(&span)?).map(|(_, d)| d.clone())
    }

    /// The type of the innermost expression (or declared local) at `offset`, as source would
    /// spell it.
    pub fn type_at(&self, file: FileId, offset: u32) -> Option<String> {
        let (ty, ctx) = self.type_id_at(file, offset)?;
        Some(self.show(ty, ctx))
    }

    fn type_id_at(&self, file: FileId, offset: u32) -> Option<(TyId, u32)> {
        self.types
            .iter()
            .filter(|(s, _, _)| covers(*s, file, offset))
            .min_by_key(|(s, _, _)| (s.hi - s.lo, u32::MAX - s.lo))
            .map(|(_, t, c)| (*t, *c))
    }

    fn show(&self, ty: TyId, ctx: u32) -> String {
        let names = self.contexts.get(ctx as usize).map_or(&[][..], |v| &v[..]);
        self.names.show_in(ty, names)
    }

    /// Every name visible at `offset` of `file`: locals (innermost first), block-level items,
    /// the module's items and imports, then prelude items. Shadowed names are omitted.
    pub fn scope_at(&self, file: FileId, offset: u32) -> Vec<(String, DefRef)> {
        let mut out: Vec<(String, DefRef)> = vec![];
        let mut push = |name: &str, d: &DefRef| {
            if !out.iter().any(|(n, _)| n == name) {
                out.push((name.to_string(), d.clone()));
            }
        };
        let visible = |(f, lo, hi, _, _): &&(FileId, u32, u32, String, DefRef)| {
            *f == file && *lo <= offset && offset <= *hi
        };
        let mut locals: Vec<_> = self.locals.iter().filter(visible).collect();
        locals.sort_by_key(|(_, lo, _, _, _)| u32::MAX - lo);
        for (_, _, _, name, d) in locals {
            push(name, d);
        }
        let mut nested: Vec<_> = self.nested.iter().filter(visible).collect();
        nested.sort_by_key(|(_, lo, hi, _, _)| hi - lo);
        for (_, _, _, name, d) in nested {
            push(name, d);
        }
        if let Some(&m) = self.files.get(&file) {
            // `ns.x` entries are namespace members ([`Analysis::namespace_members`]).
            for (name, d) in self.module_items[m]
                .iter()
                .filter(|(n, _)| !n.contains('.'))
            {
                push(name, d);
            }
        }
        for (name, d) in &self.prelude {
            push(name, d);
        }
        out
    }

    /// The exports of namespace import `ns` of `file` (`import * as ns from …`), by name.
    pub fn namespace_members(&self, file: FileId, ns: &str) -> Vec<(String, DefRef)> {
        let Some(&m) = self.files.get(&file) else {
            return vec![];
        };
        let prefix = format!("{ns}.");
        self.module_items[m]
            .iter()
            .filter_map(|(n, d)| Some((n.strip_prefix(&prefix)?.to_string(), d.clone())))
            .collect()
    }

    /// Members usable on the expression at `offset` of `file`: `(name, definition, type)`.
    /// On a value: its fields, getters and methods (instance members of its type, including
    /// inherited ones and interface defaults, and `extend` methods). On a type name: its static
    /// members (static methods and fields, enum variants).
    pub fn members_of_type_at(&self, file: FileId, offset: u32) -> Vec<(String, DefRef, String)> {
        if let Some(d) = self.def_at(file, offset) {
            if d.kind.is_type() {
                return written_members(self.members.statics(self, &d));
            }
        }
        match self.type_id_at(file, offset) {
            Some((ty, ctx)) => written_members(self.members.instance(self, ty, ctx)),
            None => vec![],
        }
    }

    /// Members of a definition: the instance members of a local's / constant's / field's type,
    /// or the static members of a type.
    pub fn members_of(&self, def: &DefRef) -> Vec<(String, DefRef, String)> {
        if def.kind.is_type() {
            return self.members.statics(self, def);
        }
        match self.def_types.get(&def.span) {
            Some(&(ty, ctx)) => written_members(self.members.instance(self, ty, ctx)),
            None => vec![],
        }
    }

    /// The intrinsic tags of the JSX runtime of `file` (the fields of `JSX.IntrinsicElements`):
    /// `(tag, definition, attribute type)`, sorted by tag; empty when the file has no JSX
    /// runtime. `members_of` on a tag's definition lists its attributes.
    pub fn jsx_intrinsics(&self, file: FileId) -> &[(String, DefRef, String)] {
        self.jsx_tags.get(&file).map_or(&[], |tags| tags)
    }

    /// The attributes every component element of `file` accepts besides its props (the fields
    /// of its JSX runtime's `JSX.IntrinsicAttributes` other than `key`): `(name, definition,
    /// type)`, sorted by name; empty without them.
    pub fn jsx_component_attributes(&self, file: FileId) -> &[(String, DefRef, String)] {
        self.jsx_common.get(&file).map_or(&[], |attrs| attrs)
    }

    /// What the function, method, constructor or closure-valued variable `def` throws
    /// (written or inferred), spelled as source; `None` when it throws nothing or `def` is not
    /// one.
    pub fn throws_of(&self, def: &DefRef) -> Option<&str> {
        self.effects.get(&def.span)?.throws.as_deref()
    }

    /// What the function, method or constructor `def` modifies (as inferred: `this`,
    /// parameters); `None` when `def` is not one (closures included: their parameters follow
    /// the callback convention, not inference).
    pub fn mutation_of(&self, def: &DefRef) -> Option<&Mutation> {
        self.effects.get(&def.span)?.mutation.as_ref()
    }

    /// Every name in `file` that denotes something, and what.
    pub fn names_in(&self, file: FileId) -> impl Iterator<Item = (Span, &DefRef)> {
        let here = self.refs.iter().filter(move |(s, _)| s.file == file);
        here.map(|(s, d)| (*s, d))
    }

    /// Every span naming `def` (its declaration included), in source order.
    pub fn references(&self, def: &DefRef) -> Vec<Span> {
        let mut spans: Vec<Span> = self
            .refs
            .iter()
            .filter(|(_, d)| d.same_def(def))
            .map(|(s, _)| *s)
            .collect();
        spans.sort_by_key(|s| (s.file, s.lo, s.hi));
        spans.dedup();
        spans
    }
}

/// `members` without those a symbol constant names (`property_order::SYMBOL_KEY_PREFIX`): they
/// are written with the constant (`o[KEY]`), which a member list cannot name. Nor the signatures of an
/// overloaded method, which is listed itself.
fn written_members(mut members: Vec<(String, DefRef, String)>) -> Vec<(String, DefRef, String)> {
    members.retain(|(name, ..)| {
        !name.starts_with(crate::property_order::SYMBOL_KEY_PREFIX)
            && crate::overloads::sig_of(name).is_none()
    });
    members
}

#[cfg(test)]
mod tests {
    use velt_common::FileId;

    use super::*;

    /// IDE analysis of a one-file program: its error count, and whether it was checked twice.
    fn check(src: &str) -> (usize, bool) {
        let (ast, d) = velt_syntax::parse_file(FileId(0), src);
        assert!(d.is_empty(), "{d:?}");
        let m = SourceModule {
            path: "main".into(),
            is_std: false,
            package: None,
            worker_class: Default::default(),
            extra: false,
            file: FileId(0),
            ast: ast.into(),
            imports: Default::default(),
            jsx_runtime: None,
            lazy_bodies: Default::default(),
        };
        let (a, retried, _) = analyze(&[m], 0, None, crate::SEMA_STACK_BUDGET);
        let errors = a.diagnostics().iter().filter(|d| d.is_error()).count();
        (errors, retried)
    }

    /// `clear` names `this` by reference, which conflicts with the loop over `c.items`.
    const CONFLICT: &str = "class Bag { items: number[] = [10, 30];
           clear(): void { const me = this; me.items = [1]; } }
         function main() { const c = new Bag(); let s: number = 0;
           for (const it of c.items) { c.clear(); s += it; } }";

    #[test]
    fn a_borrow_conflict_is_checked_again_with_sharing() {
        assert_eq!(check(CONFLICT), (0, true));
    }

    #[test]
    fn a_type_error_is_not_checked_again() {
        let src = "class Bag { items: number[] = [10, 30];
               clear(): void { const me = this; me.items = [1]; } }
             function main() { const c = new Bag(); c.clear(); const s: string = 1; }";
        let (errors, retried) = check(src);
        assert!(errors > 0);
        assert!(!retried);
        // The type error doesn't hide a conflict: that one still triggers the second check.
        let both = CONFLICT.replace(
            "let s: number = 0;",
            "let s: number = 0; const t: string = 1;",
        );
        let (errors, retried) = check(&both);
        assert!(errors > 0);
        assert!(retried);
    }
}
