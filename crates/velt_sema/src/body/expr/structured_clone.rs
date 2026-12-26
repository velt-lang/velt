//! `structuredClone(x)` (std/prelude/clone.velt) copies with `x.clone()`, which copies anything.
//! JS's structured clone does not: it throws a `DataCloneError` for a function or a promise, and
//! copies a class instance as a plain object (its prototype is dropped). Such a value, at any
//! depth of the argument's type, is a compile error here, with what JS does and what to write
//! instead. std's own classes (`Map`, `Set`, `Date`, `RegExp`, `Error`, ...) are the ones JS
//! clones as themselves, so they are copied; their type arguments are looked into.

use rustc_hash::FxHashSet;

use velt_common::{Diagnostic, Span};

use crate::body::FnCx;
use crate::defs::DefInfo;
use crate::hir::{AdtKind, TyId, TyKind};

/// More types than this are not looked into: only a type that holds larger and larger ones of
/// itself (`type N<T> = { v: T; next: N<T[]> | null }`) has so many.
const MAX_TYPES: usize = 4096;

/// What JS's structured clone does not copy.
enum Uncloneable {
    Function,
    Promise,
    /// A class declared outside std (also behind an interface type).
    Class(TyId),
    /// A value held as `any` (`unknown`, `object`, `Function`): what it holds is known only at
    /// run time.
    Dynamic(TyId),
}

impl FnCx<'_, '_> {
    /// The first answer of `look` for `t` and the types of what a value of it holds, each looked
    /// at once, at any depth: `Err` is what else to look into.
    fn first_held<R>(
        &mut self,
        t: TyId,
        look: impl Fn(&mut Self, TyId) -> Result<R, Vec<TyId>>,
    ) -> Option<R> {
        let mut seen = FxHashSet::default();
        let mut left = vec![t];
        while let Some(t) = left.pop() {
            if seen.len() >= MAX_TYPES || !seen.insert(t) {
                continue;
            }
            // A record with named members is a brand of its record.
            if let Some(base) = self.cx.brand_base(t) {
                left.push(base);
                continue;
            }
            match look(self, t) {
                Ok(found) => return Some(found),
                // The first part is looked into before the second.
                Err(parts) => left.extend(parts.into_iter().rev()),
            }
        }
        None
    }

    /// Does a value of type `t` hold a `Record`?
    fn holds_record(&mut self, t: TyId) -> bool {
        self.first_held(t, Self::record_or_parts).is_some()
    }

    fn record_or_parts(&mut self, t: TyId) -> Result<(), Vec<TyId>> {
        if self.record_args(t).is_some() {
            return Ok(());
        }
        Err(match self.cx.ty.kind(t).clone() {
            TyKind::Array(e) => vec![e],
            TyKind::Option(p, _) => vec![p],
            TyKind::Tuple(ts) => ts,
            TyKind::Adt(d, args) => {
                let fields = match self.cx.adt(d) {
                    Some(a) if a.kind == AdtKind::Anon => {
                        a.fields.iter().map(|f| f.ty).collect::<Vec<_>>()
                    }
                    _ => vec![],
                };
                let fields = fields.into_iter().map(|f| self.cx.subst(f, &args));
                let mut parts: Vec<TyId> = fields.collect();
                parts.extend(args);
                parts.extend(self.cx.union_members(t).unwrap_or_default());
                parts
            }
            _ => vec![],
        })
    }

    /// Report an error if a value of type `t` (`structuredClone`'s argument, at `span`) holds
    /// something JS's structured clone throws for or copies as a plain object.
    pub(super) fn check_structured_clone(&mut self, t: TyId, span: Span) {
        if self.cx.has_null_prototypes() && self.holds_record(t) {
            // A copy keeps the record's mark (`Object.create(null)`), where JS's copy has
            // `Object.prototype`.
            let tn = self.cx.display(t);
            self.cx.error(
                Diagnostic::error(
                    format!("`structuredClone` of a `{tn}`, which holds a record, is not supported yet in a program that calls `Object.create(null)`"),
                    span,
                )
                .with_note("JS's copy of a prototype-less object has `Object.prototype`; copy the record with `{ ...r }`"),
            );
            return;
        }
        let Some((found, at)) = self.first_held(t, Self::uncloneable) else {
            return;
        };
        let tn = self.cx.display(t);
        let (what, note) = match found {
            Uncloneable::Function => (
                "a function".to_string(),
                "JS throws a `DataCloneError` for a function value; copy the data around it and pass the function along as it is".to_string(),
            ),
            Uncloneable::Promise => (
                "a promise".to_string(),
                "JS throws a `DataCloneError` for a promise; await it and copy its value".to_string(),
            ),
            Uncloneable::Class(c) => {
                let cn = self.cx.display(c);
                (
                    format!("an instance of class `{cn}`"),
                    format!("JS copies a class instance as a plain object: the copy is not `instanceof {cn}` and has none of its methods; write `.clone()` for a deep copy that stays a `{cn}`"),
                )
            }
            Uncloneable::Dynamic(d) => (
                format!("a value of type `{}`", self.cx.display(d)),
                "what it holds is known only at run time, and JS throws a `DataCloneError` for some values (a function, a promise) and copies a class instance as a plain object; give it a type that says what it holds".to_string(),
            ),
        };
        let inside = if at == t {
            String::new()
        } else {
            format!(" (inside `{tn}`)")
        };
        self.cx.error(
            Diagnostic::error(
                format!("`structuredClone` cannot copy {what}{inside}"),
                span,
            )
            .with_note(note),
        );
    }

    /// What JS does not clone about a value of type `t` itself, and `t`; else the types of what
    /// it holds.
    fn uncloneable(&mut self, t: TyId) -> Result<(Uncloneable, TyId), Vec<TyId>> {
        Err(match self.cx.ty.kind(t).clone() {
            TyKind::FnPtr { .. } | TyKind::Closure(_) => return Ok((Uncloneable::Function, t)),
            TyKind::Promise(..) => return Ok((Uncloneable::Promise, t)),
            TyKind::Dyn(..) if self.cx.dynamic(t).is_some() => {
                return Ok((Uncloneable::Dynamic(t), t))
            }
            TyKind::Dyn(..) => return Ok((Uncloneable::Class(t), t)),
            TyKind::Adt(d, args) => match &self.cx.info[d.0 as usize] {
                DefInfo::Adt(a) if a.kind == AdtKind::Class => {
                    if !self.cx.scopes[a.module].is_std {
                        return Ok((Uncloneable::Class(t), t));
                    }
                    // A std class: what JS clones as itself; its contents are its type
                    // arguments (`Map<K, V>`, `Set<T>`).
                    args
                }
                DefInfo::Adt(a) => {
                    let tys: Vec<TyId> = a.fields.iter().map(|f| f.ty).collect();
                    tys.into_iter().map(|f| self.cx.subst(f, &args)).collect()
                }
                DefInfo::Enum(e) => {
                    let tys: Vec<TyId> =
                        e.variants.iter().flat_map(|v| v.payload.clone()).collect();
                    tys.into_iter().map(|f| self.cx.subst(f, &args)).collect()
                }
                _ => args,
            },
            k => crate::types::contents(&k),
        })
    }
}
