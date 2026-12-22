//! The keys the values a program holds as `any` may have, for which types' objects need room for
//! keys their type lacks (`crate::extra_keys`, #5360).

use rustc_hash::FxHashSet;

use super::{callers_of, carry, collect};
use crate::ctx::Ctx;
use crate::defs::AdtInfo;
use crate::hir::{AdtKind, Callee, DefId, Expr, ExprKind as E, Intrinsic, Lit, TyId, TyKind};
use velt_common::Span;

/// How many types are looked through before any key counts as possible.
const MAX_TYPES: usize = 4096;

/// The keys values held as `any` may have.
#[derive(Default)]
pub(crate) struct KeySources {
    /// Any key: a record, a map, or a value whose type isn't known is held as `any`, or a key
    /// computed at run time is written through one.
    open: bool,
    /// The object and class types held, whose objects have their fields' keys.
    shapes: FxHashSet<DefId>,
    /// The object types among them (not classes) whose fields are all their keys, and the
    /// record types, sorted.
    pub(crate) objects: Vec<TyId>,
    /// The keys the program writes through `any` by name.
    written: FxHashSet<String>,
}

impl KeySources {
    /// May an object filled from one of the values, or written through `any`, have a key that is
    /// no field of `d`?
    pub(crate) fn may_exceed(&self, cx: &Ctx, d: DefId) -> bool {
        let Some(a) = cx.adt(d) else {
            return true;
        };
        let has = |name: &str| a.fields.iter().any(|f| f.name == name);
        self.open
            || self.written.iter().any(|k| !has(k))
            || (self.shapes.iter()).any(|&s| {
                cx.adt(s).is_none_or(|s| {
                    s.fields.iter().any(|f| !has(&f.name))
                        || members(cx, s).into_iter().any(|m| !has(m))
                })
            })
    }

    /// Those of the values live code holds as `any` (`held`) and the keys it writes through one
    /// (`written`), while bodies are checked: a value whose type is a type parameter's may have
    /// any.
    pub(crate) fn live(cx: &mut Ctx, held: Vec<TyId>, written: &[Option<String>]) -> KeySources {
        let mut out = KeySources::default();
        out.write(written);
        out.hold(cx, held);
        out
    }

    /// May a value have any key at all?
    pub(crate) fn any_key(&self) -> bool {
        self.open || !self.written.is_empty() || !self.shapes.is_empty()
    }

    fn write(&mut self, written: &[Option<String>]) {
        for k in written {
            match k {
                Some(k) => _ = self.written.insert(k.clone()),
                None => self.open = true,
            }
        }
    }

    /// Leaves out of `written`, a std definition's writes, those of an array's `length`.
    pub(crate) fn std_writes(written: &mut Vec<Option<String>>) {
        written.retain(|k| k.as_deref() != Some("length"));
    }

    /// Notes the write `e` through `any`, if it is one.
    pub(crate) fn note_write(written: &mut Vec<Option<String>>, e: &Expr) {
        let E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnySet),
            args,
        } = &e.kind
        else {
            return;
        };
        written.push(match args.get(1).map(|k| &k.kind) {
            Some(E::Lit(Lit::Str(k))) => Some(k.to_string()),
            _ => None,
        });
    }
}

/// The names of the methods and accessors an object of type `a` has: a literal's own, a class's
/// from its prototypes.
fn members<'c>(cx: &'c Ctx, a: &'c AdtInfo) -> Vec<&'c str> {
    let mut out = vec![];
    let mut cur = Some(a);
    for _ in 0..64 {
        let Some(a) = cur else { break };
        let own = a.methods.iter().filter(|(_, m)| !m.is_static);
        out.extend(own.map(|(name, _)| {
            let name = name.strip_prefix("get ").unwrap_or(name);
            name.strip_prefix("set ").unwrap_or(name)
        }));
        cur = match a.base.map(|b| cx.ty.kind(b)) {
            Some(TyKind::Adt(b, _)) => cx.adt(*b),
            _ => None,
        };
    }
    out
}

/// The keys the values held as `any` anywhere in the program may have, std's code it has
/// included (`JSON.parse` holds the records it makes).
pub(crate) fn key_sources(cx: &mut Ctx) -> KeySources {
    let mut out = KeySources::default();
    if crate::instantiation_cycles::has_growing_cycle(cx) {
        out.open = true;
        return out;
    }
    let units = collect(cx);
    let callers = callers_of(&units);
    let mut start = vec![];
    for (d, u) in &units {
        start.extend(u.held.iter().map(|&t| (*d, t, 0, Span::DUMMY)));
        let mut written = u.written.clone();
        if super::std_def(cx, *d) {
            KeySources::std_writes(&mut written);
        }
        out.write(&written);
    }
    let mut held: Vec<TyId> = vec![];
    carry(cx, &callers, start, &mut |_, t, _, _| held.push(t));
    out.hold(cx, held);
    out
}

impl KeySources {
    /// Adds the types `todo`, held as `any`, and what is read through their values.
    fn hold(&mut self, cx: &mut Ctx, mut todo: Vec<TyId>) {
        let out = self;
        let mut seen: FxHashSet<TyId> = FxHashSet::default();
        while let Some(t) = todo.pop() {
            if !seen.insert(t) {
                continue;
            }
            if seen.len() > MAX_TYPES {
                out.open = true;
                break;
            }
            match cx.ty.kind(t).clone() {
                TyKind::Array(e) | TyKind::Option(e, _) => todo.push(e),
                TyKind::Tuple(p) => todo.extend(p),
                TyKind::Map(..) | TyKind::Param(_) | TyKind::Op(..) => out.open = true,
                TyKind::Adt(d, args) => {
                    let mut parts: Vec<TyId> = vec![];
                    if let Some(e) = cx.enum_info(d) {
                        parts.extend(e.variants.iter().flat_map(|v| v.payload.iter().copied()));
                    } else if let Some(a) = cx.adt(d) {
                        if a.name == "Record" || a.name.ends_with("::Record") {
                            out.open = true;
                            out.objects.push(t);
                            continue;
                        }
                        // Node lists no keys for std's classes, whose fields are its own.
                        if a.kind == AdtKind::Class && super::std_def(cx, d) {
                            continue;
                        }
                        parts.extend(a.fields.iter().map(|f| f.ty));
                        let fields_only = a.methods.is_empty();
                        out.shapes.insert(d);
                        if cx.is_object_type(t) && fields_only {
                            out.objects.push(t);
                        }
                    }
                    for p in parts {
                        todo.push(match args.is_empty() {
                            true => p,
                            false => cx.subst(p, &args),
                        });
                    }
                }
                // An interface value may be any class or object implementing it.
                TyKind::Dyn(..) if cx.dynamic(t).is_none() => out.open = true,
                _ => {}
            }
        }
        out.objects.sort_unstable_by_key(|t| t.0);
    }
}
