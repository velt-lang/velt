//! The warning for a `catch` that misses what functions called through `any` throw (#5629).
//!
//! A program whose calls through `any` throw is checked again where a check that follows their
//! errors has an error itself: with those calls off near the place in the way, else everywhere
//! ([`Ctx::without_any_calls`]), so that it compiles as one that converts no throwing function. A
//! `catch` around such a call then misses the error, where Node takes it. The check given up
//! knows what stood in the way, and the last one which calls are off: the first `catch` of the
//! program's own (not std's or a package's) that one of them is behind is named, once.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};

use crate::body::{FnCx, Frame};
use crate::ctx::Ctx;
use crate::defs::{FnKind, ThrowSrc};
use crate::hir::{DefId, TyId, TyKind};

/// Why a check that followed the errors of calls through `any` was given up, and the first `catch`
/// of the program's own that takes one.
#[derive(Clone)]
pub(crate) struct Missed {
    catch: Option<Span>,
    cause: Cause,
}

#[derive(Clone)]
enum Cause {
    /// A function (what to call it and where) whose `throws` leaves out what a call through `any` throws.
    Clause {
        name: String,
        at: Span,
        allowed: String,
    },
    /// A function made where a value held as `any` was converted to a function type that throws
    /// only `allowed`: no code of the program's to point at.
    Converted { allowed: String },
    /// The check that follows the errors reports this.
    Error { message: String, at: Span },
}

crate::units::codec::structs! {
    Missed { catch, cause }
}
crate::units::codec::enums! {
    @fielded Cause {
        0 => Clause { name, at, allowed },
        1 => Converted { allowed },
        2 => Error { message, at },
    }
}

/// A `catch` clause of the program's own code.
#[derive(Clone)]
pub(crate) struct OwnCatch {
    at: Span,
    srcs: Vec<ThrowSrc>,
    /// The error of a call through `any` is among what it takes.
    takes_any: bool,
}

/// What is stored as a value of a function type's site.
#[derive(Default)]
struct Stored {
    /// The closures made for it.
    closures: Vec<DefId>,
    /// The sites whose values are stored there.
    from: Vec<Span>,
}

/// What the search for the `catch` clauses behind a call has been through (`Ctx::first_catch`).
#[derive(Default)]
struct Seen {
    fns: FxHashSet<DefId>,
    /// Of `Ctx::throw_groups`.
    groups: FxHashSet<usize>,
    sites: FxHashSet<Span>,
    /// By the site of a function type. Built at the first call of a function value.
    made: Option<FxHashMap<Span, Stored>>,
    /// The closures whose type names its errors, by that type: one written in a parameter's type
    /// (`(x: number) => number throws E`) has no site. Built at the first call of such a value,
    /// and each type is looked at once.
    typed: Option<FxHashMap<TyId, Vec<DefId>>>,
}

impl Ctx<'_> {
    /// Keeps `check` if it is a `catch` clause's in the program's own code, not std's or a
    /// package's, in a check that follows the errors of calls through `any`. `takes`: what the
    /// clause takes, as inference has it.
    pub(super) fn note_catch(&mut self, check: &super::ThrowCheck, takes: Option<TyId>) {
        let at = check.span;
        if at == Span::DUMMY || !self.catch_spans.contains(&at) || !self.any_calls_flagged() {
            return;
        }
        let module = self.modules.iter().find(|m| m.file == at.file);
        if module.is_none_or(|m| m.is_std || m.is_dependency()) {
            return;
        }
        let any = self.any_type();
        let takes_any = takes
            .zip(any)
            .is_some_and(|(t, any)| t == any || self.error_members(t).contains(&any));
        self.own_catches.push(OwnCatch {
            at,
            srcs: check.srcs.clone(),
            takes_any,
        });
    }

    /// The `throws` of the closure at `at`, which allows `allowed`, is reported for throwing `m`:
    /// if that is the error of a call through `any`, it is what stands in the way.
    pub(super) fn note_clause_any(&mut self, at: Span, m: TyId, allowed: Option<TyId>) {
        if self.any_calls_flagged() && Some(m) == self.any_type() {
            if let Some(t) = allowed {
                self.any_calls_off_at.get_or_insert((at, t));
            }
        }
    }

    /// In a check about to be given up for following the errors of calls through `any`: what stood
    /// in the way, and the first `catch` of the program's own code that takes one.
    pub(crate) fn missed_catch(&mut self) -> Option<Missed> {
        let (cause, stop) = self.any_calls_cause()?;
        let stop: FxHashSet<DefId> = stop.into_iter().collect();
        let catch = self.first_catch(&stop, |c| c.takes_any).map(|c| c.0);
        Some(Missed { catch, cause })
    }

    /// The warning for what `m` says of an earlier check, after the last one: for the `catch`
    /// found there when no call through `any` throws in the program, else for the first one behind
    /// a call that is off. `None` when no `catch` misses anything.
    pub(crate) fn still_missed(&mut self, m: Missed) -> Option<Diagnostic> {
        let seeds = &self.fn_sites.seeds;
        if seeds.any_calls_off {
            return m.catch.map(|c| m.cause.warning(c, true));
        }
        if seeds.any_calls_off_in.is_empty() {
            return None;
        }
        let (tries, fns) = (
            std::mem::take(&mut self.any_off_catches),
            std::mem::take(&mut self.any_off_fns),
        );
        let (catch, _) = self.first_catch(&fns, |c| tries.contains(&c.at))?;
        Some(m.cause.warning(catch, false))
    }

    /// The warning for the first `catch` behind a closure whose written `throws` leaves out what
    /// its calls through `any` throw, in a program where they do: no check is given up for those,
    /// their errors stay in the closure (`Frame::any_calls_kept`).
    pub(crate) fn missed_by_clause(&mut self) -> Option<Diagnostic> {
        if !self.any_calls_flagged() {
            return None;
        }
        let mut kept = std::mem::take(&mut self.any_kept_fns);
        kept.retain(|&d| {
            self.closure_clause(d)
                .is_some_and(|t| !self.takes_every_error(t))
        });
        let (catch, from) = self.first_catch(&kept, |_| false)?;
        let from = from?;
        let allowed = self.closure_clause(from)?;
        Some(self.clause_cause(from, allowed).warning(catch, false))
    }

    /// Does a function that may throw `t` let every `Error` out, which is what is thrown but for a
    /// value like `throw "text"`?
    fn takes_every_error(&mut self, t: TyId) -> bool {
        let error = self.prelude_adt("Error");
        let members = self.error_members(t);
        (members.into_iter())
            .any(|m| matches!(self.ty.kind(m), TyKind::Adt(e, _) if Some(*e) == error))
    }

    /// The errors the closure `d`'s type names, if it names some.
    fn closure_clause(&self, d: DefId) -> Option<TyId> {
        let clause = self.fn_info(d).declared_throws.and_then(|t| t.ty);
        clause.filter(|&t| t != self.ty.never)
    }

    /// `f`'s `throws`, which allows `allowed`, leaves out what a call through `any` throws.
    fn clause_cause(&self, f: DefId, allowed: TyId) -> Cause {
        let info = self.fn_info(f);
        if info.name_span == Span::DUMMY {
            return Cause::Converted {
                allowed: self.display(allowed),
            };
        }
        Cause::Clause {
            name: match info.kind {
                FnKind::Closure => "this function".to_string(),
                _ => format!("`{}`", super::checks::short_name(&info.name)),
            },
            at: info.name_span,
            allowed: self.display(allowed),
        }
    }

    /// A call through `any` in the closure `d`, checked in `frame`, has an error that doesn't
    /// leave it: where such calls are off, or as its function type can't take it.
    pub(crate) fn note_any_off_in(&mut self, d: DefId, frame: &Frame) {
        if frame.any_off_seen {
            match frame.any_calls_kept {
                true => self.any_kept_fns.insert(d),
                false => self.any_off_fns.insert(d),
            };
        }
    }

    /// The first `catch` of the program's own code that `own` says yes to, or that what one of the
    /// functions `behind` throws may reach, with that function.
    fn first_catch(
        &mut self,
        behind: &FxHashSet<DefId>,
        own: impl Fn(&OwnCatch) -> bool,
    ) -> Option<(Span, Option<DefId>)> {
        let mut catches = std::mem::take(&mut self.own_catches);
        catches.sort_by_key(|c| (c.at.file, c.at.lo));
        // For all the `catch` clauses together: what doesn't lead there from one doesn't from any.
        let mut seen = Seen::default();
        for c in catches {
            if own(&c) {
                return Some((c.at, None));
            }
            if behind.is_empty() {
                continue;
            }
            if let Some(f) = self.comes_from(&c.srcs, behind, &mut seen) {
                return Some((c.at, Some(f)));
            }
        }
        None
    }

    /// The one of the functions `behind` that what `srcs` throw may come out of. `seen`: what is known not
    /// to lead there, which this adds to.
    fn comes_from(
        &mut self,
        srcs: &[ThrowSrc],
        behind: &FxHashSet<DefId>,
        seen: &mut Seen,
    ) -> Option<DefId> {
        let mut work = vec![];
        self.called(srcs, seen, &mut work);
        while let Some(g) = work.pop() {
            crate::check_work::add_missed_catch_step();
            if behind.contains(&g) {
                return Some(g);
            }
            if seen.fns.insert(g) {
                let srcs = std::mem::take(&mut self.fn_info_mut(g).throw_srcs);
                self.called(&srcs, seen, &mut work);
                self.fn_info_mut(g).throw_srcs = srcs;
            }
        }
        None
    }

    /// Adds to `out` the functions `srcs` may call: the one named with its overrides, those that
    /// implement an interface's method, and the closures made for the function type a called value
    /// was read from. Each group and each function type once (`seen`).
    fn called(&mut self, srcs: &[ThrowSrc], seen: &mut Seen, out: &mut Vec<DefId>) {
        for s in srcs {
            let group = match s {
                ThrowSrc::Call(g, ..) => {
                    out.push(*g);
                    self.throw_groups().group_of(*g)
                }
                ThrowSrc::Slot { iface, slot, .. } => self.throw_groups().slot_group(*iface, *slot),
                ThrowSrc::Indirect(_, Some(site), _) => {
                    self.made_for(*site, seen, out);
                    None
                }
                ThrowSrc::Indirect(t, None, _) => {
                    let by_type = seen.typed.take().unwrap_or_else(|| self.typed_closures());
                    let by_type = seen.typed.insert(by_type);
                    out.extend(by_type.remove(t).into_iter().flatten());
                    None
                }
                _ => None,
            };
            if let Some(k) = group.filter(|&k| seen.groups.insert(k)) {
                out.extend(self.throw_groups().list[k].members.iter().copied());
            }
        }
    }

    /// The closures whose function type names errors, by that type.
    fn typed_closures(&mut self) -> FxHashMap<TyId, Vec<DefId>> {
        let mut out: FxHashMap<TyId, Vec<DefId>> = FxHashMap::default();
        for d in self.unit_fns() {
            if self.fn_info(d).kind != FnKind::Closure {
                continue;
            }
            if let Some(clause) = self.closure_clause(d) {
                let t = super::checks::closure_type(self, d, Some(clause));
                out.entry(t).or_default().push(d);
            }
        }
        out
    }

    /// Adds to `out` the closures made for the function type written at `site`, or for one whose
    /// values are stored there (a parameter handed on).
    fn made_for(&mut self, site: Span, seen: &mut Seen, out: &mut Vec<DefId>) {
        if seen.made.is_none() {
            let mut made: FxHashMap<Span, Stored> = FxHashMap::default();
            for d in self.unit_fns() {
                if self.fn_info(d).kind == FnKind::Closure {
                    if let Some(s) = self.closure_site(d) {
                        made.entry(s).or_default().closures.push(d);
                    }
                }
            }
            for (from, to) in self.site_flows() {
                made.entry(to).or_default().from.push(from);
            }
            seen.made = Some(made);
        }
        let made = seen.made.as_ref().expect("ICE: closures by site");
        let mut work = vec![site];
        while let Some(s) = work.pop() {
            if seen.sites.insert(s) {
                if let Some(Stored { closures, from }) = made.get(&s) {
                    out.extend(closures);
                    work.extend(from);
                }
            }
        }
    }

    /// Why this check is given up: the function whose `throws` can't take an `any`
    /// ([`Ctx::any_call_report`], [`Ctx::note_clause_any`]), with that function, or else its first
    /// error.
    fn any_calls_cause(&self) -> Option<(Cause, Option<DefId>)> {
        let clause = self.any_calls_off_at.and_then(|(key, allowed)| {
            let f = (self.unit_fns().into_iter()).find(|&d| self.fn_info(d).span == key)?;
            Some((f, allowed))
        });
        if let Some((f, allowed)) = clause {
            return Some((self.clause_cause(f, allowed), Some(f)));
        }
        let d = self.diags.iter().find(|d| d.is_error())?;
        let cause = Cause::Error {
            message: d.message.clone(),
            at: d.labels.first().map_or(Span::DUMMY, |l| l.span),
        };
        Some((cause, None))
    }
}

impl FnCx<'_, '_> {
    /// A call being checked throws what a function called through `any` does, and such calls are
    /// off here (`any_calls_off_here`), or kept in the closure: noted for the `try` around it, else for the function (a
    /// closure's once its body is checked, `body::expr::closure`).
    pub(crate) fn note_any_off(&mut self) {
        if self.f.catch_depth > 0 || self.f.kind == FnKind::Closure {
            self.f.any_off_seen = true;
        } else if let Some(d) = self.body_def {
            self.cx.any_off_fns.insert(d);
        }
    }
}

impl Cause {
    /// The warning at `catch`. `everywhere`: no call through `any` of the program throws.
    fn warning(&self, catch: Span, everywhere: bool) -> Diagnostic {
        let msg = "this `catch` misses what a function called through `any` throws";
        let d = Diagnostic::warning(msg, catch);
        let ends = match everywhere {
            true => "no `catch` of the program takes such an error: it ends the program as uncaught. Node catches it",
            false => "such an error ends the program as uncaught here. Node catches it",
        };
        match self {
            Cause::Clause { name, at, allowed } => d
                .with_label(*at, format!("{name} may throw only `{allowed}`"))
                .with_note(ends)
                .with_note(format!(
                    "a call through `any` in {name} may throw anything, not only `{allowed}`: catch the error inside {name}, or leave out its `throws`"
                )),
            Cause::Converted { allowed } => d.with_note(ends).with_note(format!(
                "a function held as `any` was converted to a function type that throws only `{allowed}` (a wrapper cast to the type of the function it wraps): what else it throws isn't caught, so catch that inside the wrapper"
            )),
            Cause::Error { message, at } => d
                .with_label(*at, message.clone())
                .with_note(ends)
                .with_note("a check that follows such errors reports the error marked above, so they are left out: change that code so that it compiles with them (a caught value is an `any` then: `e as MyError`)"),
        }
    }
}
