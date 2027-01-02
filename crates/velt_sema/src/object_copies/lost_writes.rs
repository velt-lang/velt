//! The warning at a write to an object that a cast through `any` copied (#8084): `const x = o as T` is the
//! object `o` holds only where a view of it at `T` works (`crate::view_refusal`). At another type, one
//! with a tuple or a function of other parameters, `x` is an object of its own, and what is written to it is
//! lost for `o`, and what is written to `o` later for `x`, where Node has one object.
//!
//! The program still builds, and it says so only where the loss is certain to be seen: `x.f = v` is a
//! statement, `o.f` is read by that name in a later statement of the same block, and `o` is used in no
//! other way in between (it may be written there, or by who it is handed to). The same with the two the
//! other way round, where `x` is declared above the write. Both are constants, or variables that are given
//! no other value. Nor is it said where a
//! statement above in the block writes the field of the other one: a program that writes both. A part of
//! `x` (`x.p.f = v`) may be shared with `o`: a write to one says nothing.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::extra_keys::named::{CastFrom, Constant};
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, Lit, LocalDef, LocalId, Stmt,
    StmtKind, TyKind,
};
use crate::visit_ref::{self, Visit};

/// Once the check is over, which knows what views the program has.
pub(crate) fn warn(cx: &mut Ctx) {
    if cx.added_keys.cast_from.is_empty() || cx.added_keys.proxies {
        return;
    }
    let casts = std::mem::take(&mut cx.added_keys.cast_from);
    let given = given(cx);
    let copies: Vec<CastFrom> = (casts.iter().copied())
        .filter(|c| ![c.made, c.of].iter().any(|v| given.contains(v)))
        .filter(|c| is_copy(cx, *c))
        .collect();
    cx.added_keys.cast_from = casts;
    if copies.is_empty() {
        return;
    }
    let mut lost: Vec<Write> = vec![];
    for d in (0..cx.defs.len() as u32).map(DefId) {
        let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
            continue;
        };
        if !crate::any_iface_sites::std_def(cx, d) {
            let mut blocks = Blocks {
                cx,
                locals: &f.body.locals,
                copies: &copies,
                lost: &mut lost,
            };
            visit_ref::block(&f.body.block, &mut blocks);
        }
    }
    lost.sort_by_key(|w| (w.span.file, w.span.lo));
    lost.dedup_by_key(|w| w.span);
    for w in lost {
        let to = cx.display(w.cast.to);
        let msg = match w.side {
            Side::Copy => format!(
                "this write is lost for the object that was cast: the value of type `{to}` is a copy of it"
            ),
            Side::Object => format!(
                "this write is lost for the value of type `{to}` that the object was cast to: it is a copy"
            ),
        };
        let note = "a tuple, a number of another size or a function of other parameters is stored in \
                    another way, so the cast makes a new object, where Node keeps the one. Write to the \
                    one that is read, or cast the object to a type with the fields it has";
        cx.error(Diagnostic::warning(msg, w.span).with_note(note));
    }
}

/// The variables the program gives another value than the one they are declared with.
fn given(cx: &Ctx) -> FxHashSet<Constant> {
    let mut find = FindGiven {
        within: DefId(0),
        locals: vec![],
        globals: vec![],
        around: FxHashMap::default(),
    };
    for (i, f) in cx.defs.iter().enumerate() {
        let d = DefId(i as u32);
        if let (Some(Def::Fn(f)), false) = (f, crate::any_iface_sites::std_def(cx, d)) {
            find.within = d;
            visit_ref::block(&f.body.block, &mut find);
        }
    }
    let run = |d: DefId| match cx.defs.get(d.0 as usize) {
        Some(Some(Def::Fn(f))) => Some(f),
        _ => None,
    };
    // A closure's own number for a variable it captures is that variable, around it.
    let declared = |(mut d, mut l): (DefId, LocalId)| loop {
        let f = run(d)?;
        let around = find.around.get(&d).copied();
        match (f.captures.iter().find(|c| c.inner == l)).zip(around) {
            Some((c, outer)) => (d, l) = (outer, c.outer),
            None => return Some(Constant::Local(f.body.locals.get(l.0 as usize)?.span)),
        }
    };
    (find.locals.iter().filter_map(|l| declared(*l)))
        .chain(find.globals.iter().map(|g| Constant::Global(*g)))
        .collect()
}

/// The variables that functions give a value, and the function around each closure.
struct FindGiven {
    within: DefId,
    locals: Vec<(DefId, LocalId)>,
    globals: Vec<DefId>,
    around: FxHashMap<DefId, DefId>,
}

impl Visit for FindGiven {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => match &place.kind {
                E::Local(l, _) => self.locals.push((self.within, *l)),
                E::Global(d) => self.globals.push(*d),
                _ => {}
            },
            E::Closure(d) => _ = self.around.insert(*d, self.within),
            _ => {}
        }
    }
}

/// Is the value of such a cast another object than the one it is of?
fn is_copy(cx: &mut Ctx, c: CastFrom) -> bool {
    let (from, to) = (cx.view_core(c.from), cx.view_core(c.to));
    let object = |cx: &Ctx, t| matches!(cx.ty.kind(t), TyKind::Adt(d, _) if crate::extra_keys::keeps(cx, *d));
    object(cx, from)
        && object(cx, to)
        && !cx.one_type(from, to)
        && !cx.object_impls.views.accepted.contains(&(from, to))
}

/// The constant `e` names in code with these locals.
fn constant(e: &Expr, locals: &[LocalDef]) -> Option<Constant> {
    match e.kind {
        E::Local(l, _) => Some(Constant::Local(locals.get(l.0 as usize)?.span)),
        E::Global(g) => Some(Constant::Global(g)),
        _ => None,
    }
}

/// Which of the two objects.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    /// The one the cast made.
    Copy,
    /// The one that was cast.
    Object,
}

/// A statement that writes a field of one of the two.
struct Write {
    cast: CastFrom,
    side: Side,
    span: Span,
}

/// Finds the lost writes among the statements of each block.
struct Blocks<'a> {
    cx: &'a Ctx<'a>,
    locals: &'a [LocalDef],
    copies: &'a [CastFrom],
    lost: &'a mut Vec<Write>,
}

impl Visit for Blocks<'_> {
    fn block(&mut self, b: &Block) {
        for (i, s) in b.stmts.iter().enumerate() {
            let Some((of, field, span)) = written(self.cx, s, self.locals) else {
                continue;
            };
            for &cast in self.copies {
                let (side, other) = match of {
                    of if of == cast.made => (Side::Copy, cast.of),
                    of if of == cast.of && self.declared_above(cast.made, span) => {
                        (Side::Object, cast.made)
                    }
                    _ => continue,
                };
                let both = b.stmts[..i].iter().any(|s| {
                    written(self.cx, s, self.locals)
                        .is_some_and(|(of, name, _)| of == other && name == field)
                });
                if !both && self.reads_next(b, i + 1, (other, &field)) {
                    self.lost.push(Write { cast, side, span });
                }
            }
        }
    }
}

impl Blocks<'_> {
    /// Is the first use of `of` from statement `at` of `b` on a read of `field`?
    fn reads_next(&self, b: &Block, at: usize, (of, field): (Constant, &str)) -> bool {
        let mut next = Uses {
            cx: self.cx,
            of,
            locals: self.locals,
            field,
            read: std::ptr::null(),
            found: None,
        };
        for s in &b.stmts[at..] {
            visit_ref::stmt(s, &mut next);
        }
        if let Some(e) = &b.value {
            visit_ref::expr(e, &mut next);
        }
        next.found == Some(Use::Field)
    }

    /// Is the constant `c` declared above `span`? What is written before the cast is in the copy.
    fn declared_above(&self, c: Constant, span: Span) -> bool {
        let at = match c {
            Constant::Local(at) => at,
            Constant::Global(d) => match self.cx.defs.get(d.0 as usize) {
                Some(Some(Def::Global(g))) => g.span,
                _ => return false,
            },
        };
        at.file == span.file && at.lo < span.lo
    }
}

/// The constant that `s` writes a field of, an object's or an `any`'s, the field's name, and where.
fn written(cx: &Ctx, s: &Stmt, locals: &[LocalDef]) -> Option<(Constant, String, Span)> {
    let StmtKind::Expr(e) = &s.kind else {
        return None;
    };
    let (of, name) = match &e.kind {
        E::Assign { place, .. } | E::CompoundAssign { place, .. } => field_of(cx, place)?,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::AnySet),
            args,
        } => named(args)?,
        _ => return None,
    };
    Some((constant(of, locals)?, name.to_string(), e.span))
}

/// The object and the field's name, where `e` is a field of one.
fn field_of<'e>(cx: &'e Ctx, e: &'e Expr) -> Option<(&'e Expr, &'e str)> {
    let E::Field { base, index, .. } = &e.kind else {
        return None;
    };
    let TyKind::Adt(d, _) = cx.ty.kind(base.ty) else {
        return None;
    };
    let field = cx.adt(*d)?.fields.get(*index as usize)?;
    Some((base, &field.name))
}

/// The `any` and the name of its member, where `args` of a read or a write have one.
fn named(args: &[Expr]) -> Option<(&Expr, &str)> {
    match args {
        [of, key, ..] => match &key.kind {
            E::Lit(Lit::Str(name)) => Some((of, name)),
            _ => None,
        },
        _ => None,
    }
}

/// How the object is used first after the write.
#[derive(PartialEq)]
enum Use {
    /// The field that was written is read.
    Field,
    /// Any other way, which may write it.
    Other,
}

/// Looks for the first use of `of`, a read of another field of it aside.
struct Uses<'a> {
    cx: &'a Ctx<'a>,
    of: Constant,
    locals: &'a [LocalDef],
    field: &'a str,
    /// The object of the field read being visited, which stands for no use of its own.
    read: *const Expr,
    found: Option<Use>,
}

impl Visit for Uses<'_> {
    fn expr(&mut self, e: &Expr) {
        if self.found.is_some() {
            return;
        }
        let read = match &e.kind {
            // Its place is no read: the visit comes to it next.
            E::Assign { place, .. } => {
                let of = field_of(self.cx, place).and_then(|f| constant(f.0, self.locals));
                self.found = (of == Some(self.of)).then_some(Use::Other);
                return;
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyGet),
                args,
            } => named(args),
            _ => field_of(self.cx, e),
        };
        if let Some((of, name)) = read.filter(|r| constant(r.0, self.locals) == Some(self.of)) {
            self.read = of;
            self.found = (name == self.field).then_some(Use::Field);
            return;
        }
        if constant(e, self.locals) == Some(self.of) && !std::ptr::eq(e, self.read) {
            self.found = Some(Use::Other);
        }
    }
}
