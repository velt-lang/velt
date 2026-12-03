//! What the program does with each class field that the `perf/cycle-capable` lint may offer to
//! make `weak` (docs/internals/design/cycles.md "The lint"): where it is written, and whether
//! each write is a back link's, and the uses a `weak` field does not support. Read from the
//! checked program, only when the lint asks (velt_vir `CycleEdge::Field`).
//!
//! A write `x.f = y` is a back link's when the statement right before or after it, in the same
//! block, puts `x` into another field of `y` with std's own add (`y.children.push(x)`,
//! `y.items.set(k, x)` of a `Map`, `y.members.add(x)` of a `Set`, `y.kids[i] = x`): then `y`
//! holds `x` whenever `x.f` points at `y` (nothing runs between the two, so neither variable is
//! assigned in between). A write of `null` needs nothing. Any other write (of a value that is not
//! a variable, through `??=`, apart from the add, under a condition the add is not under, with a
//! reassignment of either variable between, beside a user method named `push`, beside an add
//! whose index, key or other argument is more than a literal, a variable or a field read of one:
//! it runs before the add reads `x`, and a closure called there could assign `x`) makes the field
//! no back link. Whether `y`
//! outlives `x` is not known here, nor anywhere in the compiler: the lint's `weak` edit is
//! applied only by hand.

use rustc_hash::FxHashMap;

use velt_common::Span;

use crate::hir::{Block, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, Lit, LocalId, Pat};
use crate::hir::{PatKind, Program, StmtKind as S, TyId, TyKind};
use crate::visit_ref::{self, Visit};

/// A field, by the class that declares it (the most basic one that has it) and its index.
pub type FieldKey = (DefId, u32);

/// What the program does with one field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldUse {
    /// Writes of a value other than `null`, each a back link's.
    pub back_writes: u32,
    /// A write that is no back link's.
    pub other_write: Option<Span>,
    /// A read a test narrowed (`if (x.f !== null) x.f.g()`), which a `weak` field does not.
    pub narrowed: Option<Span>,
    /// A destructuring of the field (`const { f } = x`), not implemented for a `weak` one.
    pub destructured: Option<Span>,
}

impl FieldUse {
    /// Is every write of the field a back link's (and is there one)?
    pub fn back_link(&self) -> bool {
        self.back_writes > 0 && self.other_write.is_none()
    }
}

/// The uses of the class fields of `p`, by field.
pub fn field_uses(p: &Program) -> FxHashMap<FieldKey, FieldUse> {
    let mut out: FxHashMap<FieldKey, FieldUse> = FxHashMap::default();
    for d in &p.defs {
        let Def::Fn(f) = d else { continue };
        let mut w = Walk {
            p,
            uses: &mut out,
            writes: vec![],
            owns: vec![],
            fields: FxHashMap::default(),
            others: vec![],
        };
        visit_ref::block(&f.body.block, &mut w);
        let Walk {
            writes,
            owns,
            fields,
            others,
            ..
        } = w;
        let mut at = FxHashMap::default();
        statements(&f.body.block, &mut 0, &mut at);
        // Two statement expressions next to each other in one block: nothing runs between them,
        // so neither variable is assigned in between.
        let beside = |a: Span, b: Span| match (at.get(&a), at.get(&b)) {
            (Some(&(ba, ia)), Some(&(bb, ib))) => ba == bb && ia.abs_diff(ib) == 1,
            _ => false,
        };
        // A read the walk saw wrapped as another type at the field's own span: narrowed.
        for (span, ty) in others {
            if let Some(&(key, fty)) = fields.get(&span) {
                if fty != ty {
                    out.entry(key).or_default().narrowed.get_or_insert(span);
                }
            }
        }
        for (key, x, y, span) in writes {
            let held =
                (owns.iter()).any(|&(c, k, o, s)| c == y && k == x && o != key && beside(span, s));
            let u = out.entry(key).or_default();
            match held {
                true => u.back_writes += 1,
                false => {
                    u.other_write.get_or_insert(span);
                }
            }
        }
    }
    out
}

/// Per closure of `p`: the function that creates it. The lint tells a closure's capture of a
/// local binding from one of a parameter with it (velt_vir `CycleEdge::Capture`).
pub fn closure_parents(p: &Program) -> FxHashMap<DefId, DefId> {
    let mut out = FxHashMap::default();
    for (i, d) in p.defs.iter().enumerate() {
        let Def::Fn(f) = d else { continue };
        crate::visit::exprs(&f.body.block, &mut |e: &Expr| {
            if let E::Closure(c) = e.kind {
                out.insert(c, DefId(i as u32));
            }
        });
    }
    out
}

struct Walk<'a> {
    p: &'a Program,
    uses: &'a mut FxHashMap<FieldKey, FieldUse>,
    /// Writes `x.f = y` of two variables: field, `x`, `y`, where.
    writes: Vec<(FieldKey, LocalId, LocalId, Span)>,
    /// `y` puts `x` into its field: `y`, `x`, that field, the expression that does it.
    owns: Vec<(LocalId, LocalId, FieldKey, Span)>,
    /// The field reads, by span.
    fields: FxHashMap<Span, (FieldKey, TyId)>,
    /// Other expressions that may be a field read narrowed: span, type.
    others: Vec<(Span, TyId)>,
}

/// The expression statements of `b` and the blocks of its statements, by span: (block, index).
/// Blocks inside expressions are left out (nothing there pairs).
fn statements(b: &Block, n: &mut usize, out: &mut FxHashMap<Span, (usize, usize)>) {
    let id = *n;
    *n += 1;
    for (i, s) in b.stmts.iter().enumerate() {
        match &s.kind {
            S::Expr(e) => {
                out.insert(e.span, (id, i));
            }
            S::If { then, els, .. } => {
                statements(then, n, out);
                if let Some(b) = els {
                    statements(b, n, out);
                }
            }
            S::While { body, .. } | S::ForOf { body, .. } => statements(body, n, out),
            S::Try {
                body,
                catch,
                finally,
            } => {
                statements(body, n, out);
                if let Some((_, b)) = catch {
                    statements(b, n, out);
                }
                if let Some(b) = finally {
                    statements(b, n, out);
                }
            }
            S::Block(b) => statements(b, n, out),
            _ => {}
        }
    }
}

impl Walk<'_> {
    /// The field `index` of a value of type `t`, by the class that declares it.
    fn key(&self, t: TyId, index: u32) -> Option<FieldKey> {
        let TyKind::Adt(mut d, _) = self.p.types.kind(t) else {
            return None;
        };
        // Inherited fields are a prefix: the field belongs to the most basic class that has it.
        while let Def::Adt(a) = &self.p.defs[d.0 as usize] {
            let Some(b) = a.base else { break };
            match self.p.types.kind(b) {
                TyKind::Adt(bd, _) if adt_fields(self.p, *bd) > index => d = *bd,
                _ => break,
            }
        }
        Some((d, index))
    }

    /// `e` as the field it reads: the field and the variable it is read from.
    fn field_of_local(&self, e: &Expr) -> Option<(FieldKey, LocalId)> {
        let E::Field { base, index, .. } = &peel(e).kind else {
            return None;
        };
        Some((self.key(base.ty, *index)?, local(base)?))
    }
}

fn adt_fields(p: &Program, d: DefId) -> u32 {
    match &p.defs[d.0 as usize] {
        Def::Adt(a) => a.fields.len() as u32,
        _ => 0,
    }
}

/// `e` without the conversions that keep its value.
fn peel(mut e: &Expr) -> &Expr {
    loop {
        match &e.kind {
            E::WrapSome(x)
            | E::UnwrapSome(x, _)
            | E::Upcast(x)
            | E::Cast(x)
            | E::ToDyn { expr: x, .. } => e = x,
            // Another reference to the same object.
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } if args.len() == 1 => e = &args[0],
            _ => return e,
        }
    }
}

/// The variable `e` reads, if it is one.
fn local(e: &Expr) -> Option<LocalId> {
    match peel(e).kind {
        E::Local(l, _) => Some(l),
        _ => None,
    }
}

/// Does `e` run nothing that could assign a variable: a literal, a variable, or a field read of
/// one of those (no call, getter, dynamic index, assignment or `++`)? An add's other operands run
/// before it reads `x`: a closure called there could put another value in `x`.
fn plain(e: &Expr) -> bool {
    match &peel(e).kind {
        E::Local(..) | E::Lit(_) => true,
        E::Field { base, .. } => plain(base),
        _ => false,
    }
}

/// Is the call of `callee` std's own add of its arguments to its receiver: an array's `push`,
/// a `Map`'s `set`, a `Set`'s `add` (by definition, not by name: a method of the program's own
/// named `push` adds nothing anyone knows of)?
fn adds(p: &Program, callee: &Callee) -> bool {
    match callee {
        Callee::Intrinsic(Intrinsic::ArrayPush) => true,
        Callee::Def(d, _) => match &p.defs[d.0 as usize] {
            Def::Fn(f) => {
                f.name.starts_with("std/")
                    && (f.name.ends_with("::Map.set") || f.name.ends_with("::Set.add"))
            }
            _ => false,
        },
        _ => false,
    }
}

impl Visit for Walk<'_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Field { base, index, .. } => {
                if let Some(key) = self.key(base.ty, *index) {
                    self.fields.insert(e.span, (key, e.ty));
                }
            }
            // Conversions that keep the value are no narrowing.
            E::WrapSome(_) | E::Upcast(_) | E::ToDyn { .. } => {}
            _ => self.others.push((e.span, e.ty)),
        }
        match &e.kind {
            E::Assign { place, value } => {
                let target = match &place.kind {
                    E::Field { base, index, .. } => self.key(base.ty, *index).map(|k| (k, base)),
                    _ => None,
                };
                if let Some((key, base)) = target {
                    match (&peel(value).kind, local(base), local(value)) {
                        (E::Lit(Lit::Null), ..) => {}
                        (_, Some(x), Some(y)) => self.writes.push((key, x, y, e.span)),
                        _ => {
                            let u = self.uses.entry(key).or_default();
                            u.other_write.get_or_insert(e.span);
                        }
                    }
                }
                // `y.first = x`, `y.kids[i] = x` (an index that runs nothing).
                let holder = match &place.kind {
                    E::Index { base, index, .. } if plain(index) => self.field_of_local(base),
                    E::Index { .. } => None,
                    _ => self.field_of_local(place),
                };
                if let (Some((key, y)), Some(x)) = (holder, local(value)) {
                    self.owns.push((y, x, key, e.span));
                }
            }
            E::CompoundAssign { place, .. } => {
                if let E::Field { base, index, .. } = &place.kind {
                    if let Some(key) = self.key(base.ty, *index) {
                        let u = self.uses.entry(key).or_default();
                        u.other_write.get_or_insert(e.span);
                    }
                }
            }
            // Every argument runs nothing (`Map.set`'s key is one).
            E::Call { callee, args } if adds(self.p, callee) && args.iter().skip(1).all(plain) => {
                if let Some((key, y)) = args.first().and_then(|r| self.field_of_local(r)) {
                    for x in args[1..].iter().filter_map(local) {
                        self.owns.push((y, x, key, e.span));
                    }
                }
            }
            _ => {}
        }
    }

    fn pat(&mut self, p: &Pat) {
        if let PatKind::Adt { fields } = &p.kind {
            for &(i, _) in fields {
                if let Some(key) = self.key(p.ty, i) {
                    let u = self.uses.entry(key).or_default();
                    u.destructured.get_or_insert(p.span);
                }
            }
        }
    }
}
