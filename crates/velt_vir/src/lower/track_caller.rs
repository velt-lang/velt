//! Caller-tracking standard-library functions (Rust's `#[track_caller]`, implicitly): a
//! synchronous, capture-free function defined in a standard-library file whose body calls
//! `panic` directly (or calls another such function) reports the location of its call site
//! when it panics. An internal error (`panic("ICE: …")`, std's own bug) does not count: it
//! reports where it is, and neither does a branch lowering leaves out (`if (!isExactClass(this))`
//! of a class nothing in the program extends: code only a subclass's object reaches, #3817).
//! A prebuilt hook, an object's entry point, never tracks its caller (`prebuilt_hook`).
//! A small one (at most `COPY_LIMIT` HIR nodes) gets an instance per direct
//! call site (`Work::Tracked`), whose location is a compile-time constant; copies that small
//! cost little and are inlined anyway. A larger one, and one that is never inlined (`@cold`,
//! `@noInline`: what it calls may be inlined into it, however few nodes it has), has one instance that takes the location
//! as a hidden last parameter, as Rust passes it (`srcloc::ARG_LOC`), so a program does not
//! get a copy of its whole call tree per call site (in debug builds every one does,
//! `tracks_by_arg`); inside it, calls of caller-tracking functions pass that parameter on.
//! Indirect uses (function values, vtables) keep the ordinary instance.

use velt_sema::hir::{self, DefId, Intrinsic};

use super::Cx;

/// The most HIR nodes (statements and expressions) of a caller-tracking function that gets an
/// instance per call site; a larger one takes its caller's location as a parameter.
const COPY_LIMIT: usize = 64;

/// What `block_panics` collects: the direct callees and the size of the body. `exact` answers
/// whether no class of the program extends a class type, where `isExactClass` is a constant
/// `true` and lowering leaves out the branch it rules out (`FnLower::const_cond`).
struct Scan<'a> {
    callees: Vec<DefId>,
    nodes: usize,
    exact: &'a mut dyn FnMut(hir::TyId) -> bool,
}

impl Scan<'_> {
    /// `cond`'s value where lowering knows it without running it: `isExactClass(x)` of a class
    /// nothing extends, or its negation (std's code only a subclass's object reaches, #3817).
    fn known(&mut self, cond: &hir::Expr) -> Option<bool> {
        match &cond.kind {
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::IsExactClass),
                args,
            } => {
                let t = args.first()?.ty;
                (self.exact)(t).then_some(true)
            }
            hir::ExprKind::Unary {
                op: hir::UnOp::Not,
                expr,
            } => self.known(expr).map(|v| !v),
            _ => None,
        }
    }
}

impl Cx<'_> {
    /// Whether calls of `def` report their call site when it panics (memoized).
    pub(super) fn tracks_caller(&mut self, def: DefId) -> bool {
        super::record::answer("tracks_caller", def, |_| self.find_tracks_caller(def))
    }

    fn find_tracks_caller(&mut self, def: DefId) -> bool {
        if let Some(sites) = self.hir.entry_of(def) {
            return sites;
        }
        if let Some(untracked) = self.untracked.begin(def) {
            return !untracked;
        }
        let hir_prog = self.hir;
        let tracked = match (hir_prog.def(def), self.locs.as_ref()) {
            (hir::Def::Fn(f), Some(m))
                if m.is_std(f.span)
                    && !f.is_async
                    && !f.is_generator
                    && f.captures.is_empty()
                    && !untracked(&f.name)
                    && !prebuilt_hook(&f.name, self.executor_object) =>
            {
                let mut exact = |t: hir::TyId| match self.kind(t) {
                    hir::TyKind::Adt(d, _) if self.adt_def(d).kind == hir::AdtKind::Class => {
                        !self.has_subclasses(d)
                    }
                    _ => false,
                };
                let mut sc = Scan {
                    callees: vec![],
                    nodes: 0,
                    exact: &mut exact,
                };
                let direct = block_panics(&f.body.block, &mut sc);
                let (callees, nodes) = (sc.callees, sc.nodes);
                self.tracked_size.insert(def, nodes);
                direct || callees.into_iter().any(|d| self.tracks_caller(d))
            }
            _ => false,
        };
        !self.untracked.end(!tracked)
    }

    /// Whether calls of `def` (caller-tracking) pass their location as a parameter: it is
    /// larger than `COPY_LIMIT` or never inlined (module docs).
    /// Builds that share generic instances by shape (debug builds, `shapes.wanted`) pass every
    /// location as a parameter: a copy per call site is compiled again for each site and
    /// nothing inlines it there (8% of a generated application's VIR, #2707).
    pub(super) fn tracks_by_arg(&mut self, def: DefId) -> bool {
        super::record::answer("tracks_by_arg", def, |_| self.find_tracks_by_arg(def))
    }

    fn find_tracks_by_arg(&mut self, def: DefId) -> bool {
        self.tracks_caller(def)
            && (self.hir.entry_of(def).is_some()
                || self.shapes.wanted
                || self.entries
                || self.kept_out_of_line(def)
                || self.tracked_size.get(&def).is_some_and(|&n| n > COPY_LIMIT))
    }

    /// Whether `def` is marked `@cold` or `@noInline`: a copy per call site would be inlined
    /// nowhere, and each is compiled with all that is inlined into it (`viewGetKey`, a key read
    /// through a `Record` view: 112 copies of 3 kB in a page of components).
    fn kept_out_of_line(&self, def: DefId) -> bool {
        self.is_rare(def) || self.inline_of(def) == crate::vir::Inline::Never
    }
}

/// The prelude's text of an `any` (velt_sema `any_text.rs`): `anyString` and
/// `anyConcatText` hold a dispatch over every class of the program, and the others are what
/// they call. Too large to copy per call site, each keeps one instance and takes the user's call
/// site as its last argument (`at`, a `"path:line:col"` constant per site, like the hidden
/// location argument of Rust's `#[track_caller]`), which its stops write into their messages:
/// their panics get no suffix of their own ([`Cx::reports_own_site`]).
const UNTRACKED: [&str; 14] = [
    velt_common::std_hook!(any_string),
    velt_common::std_hook!(any_concat_text),
    velt_common::std_hook!(any_concat_plain),
    velt_common::std_hook!(any_text),
    velt_common::std_hook!(any_prim_text),
    velt_common::std_hook!(any_prim_try),
    velt_common::std_hook!(any_proxy_text),
    velt_common::std_hook!(any_proxy_primitive),
    velt_common::std_hook!(any_join),
    velt_common::std_hook!(any_join_seen),
    velt_common::std_hook!(any_primitive),
    velt_common::std_hook!(any_property_key),
    velt_common::std_hook!(any_primitive_plain),
    velt_common::std_hook!(any_prim_keep),
];

/// The record view hooks that stop a write or delete a fixed shape can't take (std/lang/hooks/
/// any_record.velt, #4472): lowering calls them from std's `Record` methods (record_view.rs),
/// where no call site of the program's is at hand, so their stops report none rather than a line
/// of std's.
const SITELESS: [&str; 2] = [
    velt_common::std_hook!(record_view_set_rest),
    velt_common::std_hook!(record_view_delete_one),
];

/// Is the function named `name` (its full name) one of [`UNTRACKED`] or [`SITELESS`]?
fn untracked(name: &str) -> bool {
    UNTRACKED.contains(&name) || SITELESS.contains(&name)
}

/// Is the function named `name` (its full name) a prebuilt hook (velt_common
/// `std_hooks/prebuilt.rs`)? Such a hook is its object's entry point, whose signature the table
/// fixes: no instance of it can take a call site, and a program that links the object calls that
/// one function from every site. So it does not track its caller, and its panics report where
/// they are, whether the program links the object or loads the module (where its world calls
/// it, `prebuilt_object.rs`, an instance per site would leave the entry point unlowered). The
/// executor's hooks are entry points only in a build that may link its object (`executor`,
/// `Cx::executor_object`): in any other they track their callers as other std functions do.
fn prebuilt_hook(name: &str, executor: bool) -> bool {
    type Names = std::sync::OnceLock<std::collections::HashSet<&'static str>>;
    static ALL: Names = std::sync::OnceLock::new();
    static OTHERS: Names = std::sync::OnceLock::new();
    use velt_common::std_hooks::{prebuilt, Hook, HOOKS};
    let names = match executor {
        true => &ALL,
        false => &OTHERS,
    };
    // module_blocks.velt's among them: natively its own object's, whose hooks stop nowhere.
    let its = |h: &Hook| prebuilt::object_of(h.module_entry, true) == prebuilt::EXECUTOR;
    names
        .get_or_init(|| {
            (HOOKS.iter())
                .filter(|h| h.prebuilt && (executor || !its(h)))
                .map(Hook::qualified)
                .collect()
        })
        .contains(name)
}

impl Cx<'_> {
    /// Whether `def` is a standard-library function of [`UNTRACKED`] or [`SITELESS`], whose stops
    /// report the call site passed to it, or none (its panics get no ` at …` suffix).
    pub(super) fn reports_own_site(&self, def: DefId) -> bool {
        match (self.hir.def(def), self.locs.as_ref()) {
            (hir::Def::Fn(f), Some(m)) => m.is_std(f.span) && untracked(&f.name),
            _ => false,
        }
    }
}

/// Whether `b` calls `panic` directly; collects the direct callees for the transitive check, and
/// counts the nodes.
fn block_panics(b: &hir::Block, callees: &mut Scan) -> bool {
    let mut found = false;
    for s in &b.stmts {
        found |= stmt_panics(s, callees);
    }
    if let Some(v) = &b.value {
        found |= expr_panics(v, callees);
    }
    found
}

fn stmt_panics(s: &hir::Stmt, callees: &mut Scan) -> bool {
    use hir::StmtKind as S;
    callees.nodes += 1;
    match &s.kind {
        S::Let { init: Some(e), .. } | S::Expr(e) | S::Return(Some(e)) => expr_panics(e, callees),
        S::LetPat { init, .. } => expr_panics(init, callees),
        S::If { cond, then, els } => {
            let mut f = expr_panics(cond, callees);
            match callees.known(cond) {
                Some(true) => f |= block_panics(then, callees),
                Some(false) => f |= els.as_ref().is_some_and(|b| block_panics(b, callees)),
                None => {
                    f |= block_panics(then, callees);
                    if let Some(b) = els {
                        f |= block_panics(b, callees);
                    }
                }
            }
            f
        }
        S::While {
            cond, body, step, ..
        } => {
            let step = step.as_ref().is_some_and(|e| expr_panics(e, callees));
            expr_panics(cond, callees) | block_panics(body, callees) | step
        }
        S::ForOf { iter, body, .. } => expr_panics(iter, callees) | block_panics(body, callees),
        S::Try {
            body,
            catch,
            finally,
        } => {
            let mut f = block_panics(body, callees);
            if let Some((_, h)) = catch {
                f |= block_panics(h, callees);
            }
            if let Some(b) = finally {
                f |= block_panics(b, callees);
            }
            f
        }
        S::Block(b) => block_panics(b, callees),
        S::Let { init: None, .. } | S::Return(None) | S::Break(_) | S::Continue(_) => false,
    }
}

fn exprs_panic(es: &[hir::Expr], callees: &mut Scan) -> bool {
    es.iter().fold(false, |f, e| f | expr_panics(e, callees))
}

fn expr_panics(e: &hir::Expr, callees: &mut Scan) -> bool {
    use hir::ExprKind as K;
    callees.nodes += 1;
    match &e.kind {
        K::Call { callee, args } => {
            let own = match callee {
                // An internal error (`panic("ICE: …")`) is the standard library's own bug, not
                // its caller's: it reports where it is, and needs no caller's location.
                hir::Callee::Intrinsic(Intrinsic::Panic) => !args.first().is_some_and(is_ice),
                hir::Callee::Indirect(x) => expr_panics(x, callees),
                hir::Callee::Def(d, _) => {
                    callees.callees.push(*d);
                    false
                }
                _ => false,
            };
            own | exprs_panic(args, callees)
        }
        K::Unary { expr: x, .. }
        | K::Cast(x)
        | K::Await(x)
        | K::WrapSome(x)
        | K::UnwrapSome(x, _)
        | K::UnwrapVariant { expr: x, .. }
        | K::Upcast(x)
        | K::Downcast(x)
        | K::ToDyn { expr: x, .. }
        | K::Throw(x)
        | K::Field { base: x, .. } => expr_panics(x, callees),
        K::Binary { lhs, rhs, .. }
        | K::Logical { lhs, rhs, .. }
        | K::Assign {
            place: lhs,
            value: rhs,
        }
        | K::CompoundAssign {
            place: lhs,
            value: rhs,
            ..
        }
        | K::Index {
            base: lhs,
            index: rhs,
            ..
        } => expr_panics(lhs, callees) | expr_panics(rhs, callees),
        K::If { cond, then, els } => {
            expr_panics(cond, callees) | expr_panics(then, callees) | expr_panics(els, callees)
        }
        K::Block(b) => block_panics(b, callees),
        K::AdtLit { fields: es, .. }
        | K::Variant { args: es, .. }
        | K::ArrayLit(es)
        | K::Tuple(es)
        | K::New { args: es, .. } => exprs_panic(es, callees),
        K::Match { scrutinee, arms } => {
            let mut f = expr_panics(scrutinee, callees);
            for arm in arms {
                f |= arm.guard.as_ref().is_some_and(|g| expr_panics(g, callees));
                f |= expr_panics(&arm.body, callees);
            }
            f
        }
        K::Lit(_) | K::Local(..) | K::Global(_) | K::FnRef(..) | K::Closure(_) => false,
        // Its elements count as the literal nodes of the `ArrayLit` it stands for.
        K::ConstArray(c) => {
            callees.nodes += c.values.len();
            false
        }
    }
}

/// A message that starts with `ICE:`: a literal, or a template or concatenation whose first part
/// is one.
fn is_ice(e: &hir::Expr) -> bool {
    use hir::ExprKind as K;
    match &e.kind {
        K::Lit(hir::Lit::Str(s)) => s.starts_with("ICE:"),
        K::Binary { lhs, .. } => is_ice(lhs),
        K::Call {
            callee: hir::Callee::Intrinsic(Intrinsic::StrConcat | Intrinsic::TemplateToString),
            args,
        } => args.first().is_some_and(is_ice),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    /// The record-view hooks' stops (Node's `TypeError` for a key a fixed shape has no room for)
    /// print no ` at std/…` suffix: the goldens match stderr by substring, so they can't tell.
    #[test]
    fn record_view_stops_report_no_site() {
        for hook in [
            velt_common::std_hook!(record_view_set_rest),
            velt_common::std_hook!(record_view_delete_one),
        ] {
            assert!(
                super::untracked(hook),
                "{hook} would report a line of std's"
            );
        }
    }
}
