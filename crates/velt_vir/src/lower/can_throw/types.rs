//! Function types as the solver compares them: with the type parameters of the generic
//! definition they are written in, filled in where a call or a value says by what.

use super::array_views::Viewed;
use velt_sema::hir::{AdtKind, Def, DefId, Mentions, Program, TyId, TyKind, TyTable};

/// How deep types are compared and filled in: what is below may be anything.
const DEPTH: u32 = 6;

/// What the type parameters of a definition are, by number.
pub(super) type Binds = Vec<Option<TyId>>;

/// May a value of function type `made` be one of function type `asked`? `made` is in the terms of
/// a generic definition, whose parameters this binds. A "yes" too many costs a test after a call;
/// what isn't known to differ is therefore alike. What the types throw isn't compared.
pub(super) fn alike(
    p: &Program,
    types: &TyTable,
    made: TyId,
    asked: TyId,
    binds: &mut Binds,
) -> bool {
    Alike { p, types }.ty(made, asked, binds, 0)
}

/// May an array of the type `t` be a view, where those of the types `views` may, some of them in
/// type parameters?
pub(super) fn may_be_view(
    p: &Program,
    types: &TyTable,
    (views, viewed): (&[TyId], &Viewed),
    t: TyId,
) -> bool {
    if !viewed.may(p, types, t) {
        return false;
    }
    views.contains(&t) || (views.iter()).any(|&v| alike(p, types, v, t, &mut vec![]))
}

struct Alike<'a> {
    p: &'a Program,
    /// The program's types, or lowering's, which begin with them.
    types: &'a TyTable,
}

impl Alike<'_> {
    fn ty(&self, a: TyId, b: TyId, binds: &mut Binds, depth: u32) -> bool {
        let (ka, kb) = (self.types.kind(a), self.types.kind(b));
        if let TyKind::Param(n) = ka {
            bind(binds, *n, b);
            return true;
        }
        let plain = !self.types.may_mention(a, Mentions::PARAM);
        if plain && a == b || depth > DEPTH || self.open(ka) || self.open(kb) {
            return true;
        }
        match (ka, kb) {
            // A bound may show a function that never returns as one of any result, and one of a
            // class's objects as one of a related class's: the same value.
            (TyKind::Never, _) | (_, TyKind::Never) => true,
            (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) => match d == e {
                // What a generator throws isn't compared, as a function's isn't.
                true if super::is_generator(self.p, *d) => {
                    self.all(&xs[..1], &ys[..1], binds, depth)
                }
                true => self.all(xs, ys, binds, depth),
                // Objects of one shape are one type, whichever definition names it.
                false => {
                    self.shape(ka) && self.shape(kb) || self.extends(*d, *e) || self.extends(*e, *d)
                }
            },
            (TyKind::Dyn(d, xs), TyKind::Dyn(e, ys)) => d == e && self.all(xs, ys, binds, depth),
            (TyKind::Array(x), TyKind::Array(y))
            | (TyKind::Option(x, _), TyKind::Option(y, _))
            | (TyKind::Shared(x), TyKind::Shared(y))
            | (TyKind::Ptr(x), TyKind::Ptr(y))
            // What a promise rejects with may be widened by its value's type.
            | (TyKind::Promise(x, _), TyKind::Promise(y, _)) => self.ty(*x, *y, binds, depth + 1),
            (TyKind::Map(x, v), TyKind::Map(y, w)) => {
                self.all(&[*x, *v], &[*y, *w], binds, depth)
            }
            (TyKind::Tuple(xs), TyKind::Tuple(ys)) => self.all(xs, ys, binds, depth),
            (
                TyKind::FnPtr { params: xs, ret: r, throws: t, rest: a },
                TyKind::FnPtr { params: ys, ret: s, throws: u, rest: b },
            ) => {
                if let TyKind::Param(n) = self.types.kind(*t) {
                    bind(binds, *n, *u);
                }
                // A rest parameter that is a tuple becomes parameters of their own.
                (*a || *b || self.all(xs, ys, binds, depth)) && self.ty(*r, *s, binds, depth + 1)
            }
            _ => ka == kb,
        }
    }

    fn all(&self, xs: &[TyId], ys: &[TyId], binds: &mut Binds, depth: u32) -> bool {
        xs.len() == ys.len() && (xs.iter().zip(ys)).all(|(x, y)| self.ty(*x, *y, binds, depth + 1))
    }

    fn open(&self, k: &TyKind) -> bool {
        open(self.p, self.types, k)
    }

    /// Is class `d` the class `base` or one that extends it?
    fn extends(&self, d: DefId, base: DefId) -> bool {
        let mut at = d;
        for _ in 0..64 {
            if at == base {
                return true;
            }
            let Def::Adt(a) = self.p.def(at) else {
                return false;
            };
            match a.base.map(|b| self.p.types.kind(b)) {
                Some(TyKind::Adt(b, _)) => at = *b,
                _ => return false,
            }
        }
        true
    }

    /// Is it an object type or a union that others of its shape are one with?
    fn shape(&self, k: &TyKind) -> bool {
        let TyKind::Adt(d, _) = k else { return false };
        match self.p.def(*d) {
            Def::Adt(a) => a.kind == AdtKind::Anon,
            Def::Enum(e) => e.is_union,
            _ => false,
        }
    }
}

/// May a value of type `t` have the fields of the object type `view`? Of two definitions of object
/// types, where they name the same fields.
pub(super) fn viewable(p: &Program, types: &TyTable, t: TyId, view: TyId) -> bool {
    let anon = |t: TyId| match types.kind(t) {
        TyKind::Adt(d, _) => match p.def(*d) {
            Def::Adt(a) if a.kind == AdtKind::Anon => Some((*d, &a.fields)),
            _ => None,
        },
        _ => None,
    };
    match (anon(t), anon(view)) {
        (Some((d, a)), Some((e, b))) if d != e => {
            a.len() == b.len() && a.iter().all(|f| b.iter().any(|g| g.name == f.name))
        }
        _ => alike(p, types, t, view, &mut vec![]),
    }
}

/// Parameter `n` is `t`: the first type it meets. Where it meets another one too, the two types
/// aren't one, or differ in what isn't compared; what throws by the parameter is then asked for a
/// type that may be wrong only where nothing of `made` is `asked`. A parameter that meets none
/// stays unbound, which [`fill`] makes a type alike to any.
fn bind(binds: &mut Binds, n: u32, t: TyId) {
    let n = n as usize;
    if n < 64 {
        if binds.len() <= n {
            binds.resize(n + 1, None);
        }
        binds[n].get_or_insert(t);
    }
}

/// May a type of the kind `k` be any other once its parameters are known?
pub(super) fn open(p: &Program, types: &TyTable, k: &TyKind) -> bool {
    match k {
        TyKind::Param(_) | TyKind::Op(..) | TyKind::Error => true,
        // A union of parameters may be left with one member.
        TyKind::Adt(d, args) => !args.is_empty() && matches!(p.def(*d), Def::Enum(e) if e.is_union),
        TyKind::Option(e, _) => open(p, types, types.kind(*e)),
        _ => false,
    }
}

/// `t` with its type parameters filled in; one `binds` says nothing of may be anything
/// (`TyKind::Error`, which no checked program has).
pub(super) fn fill(types: &mut TyTable, t: TyId, binds: &Binds) -> TyId {
    fill_in(types, t, binds, 0)
}

fn fill_in(types: &mut TyTable, t: TyId, binds: &Binds, depth: u32) -> TyId {
    if !types.may_mention(t, Mentions::PARAM) {
        return t;
    }
    if depth > 2 * DEPTH {
        return types.intern(TyKind::Error);
    }
    let kind = types.kind(t).clone();
    let mut f = |x: TyId| fill_in(types, x, binds, depth + 1);
    let k = match kind {
        TyKind::Param(n) => match binds.get(n as usize) {
            Some(Some(b)) => return *b,
            _ => TyKind::Error,
        },
        TyKind::Adt(d, xs) => TyKind::Adt(d, xs.into_iter().map(f).collect()),
        TyKind::Dyn(d, xs) => TyKind::Dyn(d, xs.into_iter().map(f).collect()),
        // Not reduced here: it may be anything.
        TyKind::Op(..) => TyKind::Error,
        TyKind::Array(e) => TyKind::Array(f(e)),
        TyKind::Map(k, v) => TyKind::Map(f(k), f(v)),
        TyKind::Tuple(xs) => TyKind::Tuple(xs.into_iter().map(f).collect()),
        TyKind::Option(e, n) => TyKind::Option(f(e), n),
        TyKind::Result(a, b) => TyKind::Result(f(a), f(b)),
        TyKind::Promise(v, e) => TyKind::Promise(f(v), f(e)),
        TyKind::Shared(e) => TyKind::Shared(f(e)),
        TyKind::Ptr(e) => TyKind::Ptr(f(e)),
        TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } => TyKind::FnPtr {
            params: params.into_iter().map(&mut f).collect(),
            ret: f(ret),
            throws: f(throws),
            rest,
        },
        k => k,
    };
    types.intern(k)
}
