//! What one call argument does with places while the call runs: the places it hands to the
//! callee (`direct` uses: borrowed, mutably borrowed or moved arguments, and the variables a
//! closure argument captures) and the places it mutates or moves while it is being evaluated
//! (`nested` uses, e.g. `g(xs)` modifying `xs` inside `f(xs[0], g(xs))`).
//!
//! Reading a Copy value (`xs.length`, `xs[i]` of numbers, `p.x`) is not a use here: the value
//! is copied out before the call starts, so it can't alias anything the callee sees.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalDef, LocalId, PassMode, Pat,
    PatKind, Stmt, StmtKind, TyKind, UseMode,
};
use crate::visit::{self, VisitMut};
use crate::visit_ref::{self, Visit};

use crate::ownership::validate::place_text;

/// One step from a place to a part of it. `Index` stands for any element, `Elem` for the
/// element at a known position (one an array pattern binds: `const [a, b] = xs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Proj {
    Field(u32),
    Index,
    Elem(u32),
}

// The encoding of a finished unit (`units::codec`): every variant, so a new one fails to build.
crate::units::codec::enums! {
    @fielded Proj {
        0 => Field(f0),
        1 => Index,
        2 => Elem(f0),
    }
}

impl Proj {
    /// Can the two steps reach the same part? Distinct fields or known positions can't; any
    /// element may be at a known position.
    pub fn may_meet(self, other: Proj) -> bool {
        match (self, other) {
            (Proj::Field(a), Proj::Field(b)) | (Proj::Elem(a), Proj::Elem(b)) => a == b,
            _ => true,
        }
    }
}

/// A memory location rooted at a local of the function being checked.
#[derive(Clone, Debug)]
pub(super) struct Place {
    pub root: LocalId,
    pub proj: Vec<Proj>,
}

impl Place {
    /// Can the two places share memory? One must be a prefix of the other; distinct fields
    /// and distinct known positions are disjoint, distinct indices are not (they may be equal
    /// at run time).
    pub fn overlaps(&self, other: &Place) -> bool {
        self.root == other.root && (self.proj.iter().zip(&other.proj)).all(|(a, b)| a.may_meet(*b))
    }
}

/// How a use reaches a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    Shared,
    Unique,
    Move,
}

pub(super) fn access_of(m: UseMode) -> Option<Access> {
    match m {
        UseMode::Copy => None,
        UseMode::Borrow => Some(Access::Shared),
        UseMode::BorrowMut => Some(Access::Unique),
        UseMode::Move => Some(Access::Move),
    }
}

/// A place used by an argument; `text` names it in diagnostics, `captured` says the use is a
/// closure's capture (`span` is then the closure's), and `capture` which: the closure and the
/// enclosing variable.
#[derive(Clone, Debug)]
pub(super) struct Use {
    pub place: Place,
    pub access: Access,
    pub span: Span,
    pub text: String,
    pub captured: bool,
    pub capture: Option<(DefId, LocalId)>,
    /// A value JavaScript holds by reference (a class instance or an array) handed to the
    /// callee: what another argument changes inside it while being evaluated is what
    /// JavaScript's callee sees too.
    pub identity: bool,
    /// A write through another reference to the place (a share temporary: `h.vs.length = 0`), or
    /// a function that changes the class instance it is given (`a.bump(1)`): it changes the value
    /// the place holds, never which value that is.
    pub inside: bool,
    /// The whole of a name that refers to the place (`Collector::names`): what is done to it
    /// changes what the place holds, or things in it, never which value that is.
    pub named: bool,
    /// The array of class instances a `push` adds to: it may move the elements (pointers) to a
    /// larger buffer, and releases none of them, nor changes the objects they point to.
    pub grows: bool,
}

/// Borrowing pattern bindings (`for...of` elements, `match` / destructuring bindings) point
/// into the matched place: `aliases[binding]` is that place, so `f(xs, x)` (modifying `xs`) inside
/// `for (const x of xs)` is seen as a use of `xs[..]`.
pub(super) type Aliases = FxHashMap<LocalId, Place>;

pub(super) struct Collector<'a, 'm> {
    pub cx: &'a Ctx<'m>,
    pub locals: &'a [LocalDef],
    pub aliases: &'a Aliases,
    /// Non-escaping closures held in a local (`crate::ownership::held_closures`): a call
    /// through one uses the variables it borrows, as a closure argument would.
    pub held: &'a FxHashMap<LocalId, DefId>,
    /// The params of each function that may reach a function value.
    pub value_params: &'a crate::value_params::ValueParams,
    /// What each function may replace below its params (`stores.rs`): a call that replaces
    /// nothing on the way to a part leaves it where it is.
    pub stores: &'a super::stores::Stores,
    /// The declared params (`this` too) that may be the same value, each with the first of them:
    /// `w` and `q` of `f(w: A, q: A)` when it is called as `f(a, a)`.
    pub params: &'a FxHashMap<LocalId, LocalId>,
    /// Are the names that refer to places told in the uses (`Use::named`)? Where a name's use
    /// counts as one of its place ([`inner_aliases`]).
    pub names: bool,
}

/// Add the names pattern `pat` binds by reference into the parts of `place` to `out`. With
/// `flat`, every part stands for the whole (a union's payload lives in the value itself).
pub(super) fn bind_aliases(out: &mut Aliases, pat: &Pat, place: &Place, flat: bool) {
    let part = |step: Proj| {
        let mut p = place.clone();
        if !flat {
            p.proj.push(step);
        }
        p
    };
    match &pat.kind {
        PatKind::Binding(l, UseMode::Borrow | UseMode::BorrowMut) => {
            out.insert(*l, place.clone());
        }
        PatKind::Tuple(ps) => (ps.iter().enumerate())
            .for_each(|(i, p)| bind_aliases(out, p, &part(Proj::Field(i as u32)), flat)),
        PatKind::Array { elems, .. } => (elems.iter().enumerate())
            .for_each(|(i, p)| bind_aliases(out, p, &part(Proj::Elem(i as u32)), flat)),
        PatKind::Adt { fields } => {
            (fields.iter()).for_each(|(i, p)| bind_aliases(out, p, &part(Proj::Field(*i)), flat))
        }
        PatKind::Variant { args: ps, .. } | PatKind::Or(ps) => {
            ps.iter().for_each(|p| bind_aliases(out, p, place, true))
        }
        PatKind::Some(p) => bind_aliases(out, p, place, flat),
        _ => {}
    }
}

/// The aliases of `col` and of the names the statements of `stmts` bind by reference (`const it =
/// xs[0]`, `for (const it of xs)`), so that a write through one is seen as a write of what it
/// refers to; `None` when they bind none.
pub(super) fn inner_aliases<'s>(
    col: &Collector,
    stmts: impl Iterator<Item = &'s Stmt>,
) -> Option<Aliases> {
    let mut v = Names::of(col);
    stmts.for_each(|s| visit_ref::stmt(s, &mut v));
    (v.names.len() > col.aliases.len()).then_some(v.names)
}

/// The names bound by reference in the code visited, with the closures it makes.
struct Names<'c, 'a, 'm> {
    col: &'c Collector<'a, 'm>,
    names: Aliases,
    closures: Vec<DefId>,
}

impl<'c, 'a, 'm> Names<'c, 'a, 'm> {
    fn of(col: &'c Collector<'a, 'm>) -> Self {
        Names {
            col,
            names: col.aliases.clone(),
            closures: vec![],
        }
    }

    fn bind(&mut self, pat: &Pat, value: &Expr, element: bool) {
        let col = Collector {
            aliases: &self.names,
            ..*self.col
        };
        if let Some((mut p, _)) = col.place_of(value) {
            if element {
                p.proj.push(Proj::Index);
            }
            bind_aliases(&mut self.names, pat, &p, false);
        }
    }
}

impl Visit for Names<'_, '_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::LetPat { pat, init } => self.bind(pat, init, false),
            StmtKind::ForOf { binding, iter, .. } => self.bind(binding, iter, true),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let E::Closure(d) = e.kind {
            self.closures.push(d);
        }
    }
}

/// What the variables each closure made in `body` (and in those closures) captures by reference
/// refer to, where two of them reach one object: `t` and `this` of `const t = this.t; run(() => {
/// const old = this.t.o; t.o = … })`. The function around the closure binds the name, so the
/// closure's own statements don't tell. `col`'s aliases are the function's own.
/// `made` gets every closure met.
pub(super) fn captured_names(
    col: &Collector,
    body: &Block,
    out: &mut FxHashMap<DefId, Aliases>,
    made: &mut FxHashSet<DefId>,
) {
    let mut v = Names::of(col);
    visit_ref::block(body, &mut v);
    let around = Collector {
        aliases: &v.names,
        ..*col
    };
    for d in v.closures {
        made.insert(d);
        let Some(Def::Fn(f)) = &col.cx.defs[d.0 as usize] else {
            continue;
        };
        let refs: Vec<(LocalId, Place)> = (f.captures.iter())
            .filter(|c| matches!(c.mode, PassMode::Borrow | PassMode::BorrowMut))
            .map(|c| (c.inner, around.root(c.outer)))
            .collect();
        let mut names = Aliases::default();
        for (l, p) in &refs {
            // The variable that holds the most of what this one refers to, the first of equals.
            let whole = (refs.iter())
                .filter(|(o, q)| {
                    let (n, m) = (q.proj.len(), p.proj.len());
                    o != l && (n < m || n == m && o.0 < l.0) && q.overlaps(p)
                })
                .min_by_key(|(o, q)| (q.proj.len(), o.0));
            if let Some((o, q)) = whole {
                let proj = p.proj[q.proj.len()..].to_vec();
                names.insert(*l, Place { root: *o, proj });
            }
        }
        let inner = Collector {
            aliases: &names,
            locals: &f.body.locals,
            ..*col
        };
        captured_names(&inner, &f.body.block, out, made);
        if !names.is_empty() {
            out.insert(d, names);
        }
    }
}

impl Collector<'_, '_> {
    /// The place `e` denotes and how its outermost node is used; `None` for non-places.
    pub fn place_of(&self, e: &Expr) -> Option<(Place, UseMode)> {
        match &e.kind {
            E::Local(l, m) => Some((self.root(*l), *m)),
            E::Field { base, index, mode } => {
                let (mut p, _) = self.place_of(base)?;
                p.proj.push(Proj::Field(*index));
                Some((p, *mode))
            }
            E::Index { base, mode, .. } => {
                let (mut p, _) = self.place_of(base)?;
                p.proj.push(Proj::Index);
                Some((p, *mode))
            }
            // An option's (a union's) payload lives in the value itself.
            E::UnwrapSome(base, mode)
            | E::UnwrapVariant {
                expr: base, mode, ..
            } => self.place_of(base).map(|(p, _)| (p, *mode)),
            // The same object, seen as a subclass.
            E::Downcast(base) => self.place_of(base),
            // A `shared<T>` read in place borrows the box its handle points to: whatever gives
            // the handle's place another value meanwhile (`s = shared(..)` in a closure the
            // callee runs, in the body of a loop over it) would free what is read.
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::SharedRead),
                args,
            } => {
                let (p, _) = self.place_of(args.first()?)?;
                Some((p, UseMode::Borrow))
            }
            _ => None,
        }
    }

    /// Is `e` a name that refers to a place, all of it (as [`place_of`](Self::place_of) sees it: a
    /// payload lives in the value itself)?
    pub(super) fn is_name(&self, e: &Expr) -> bool {
        match &e.kind {
            E::Local(l, _) => self.names && self.aliases.contains_key(l),
            E::UnwrapSome(x, _) | E::UnwrapVariant { expr: x, .. } | E::Downcast(x) => {
                self.is_name(x)
            }
            _ => false,
        }
    }

    pub(super) fn root(&self, l: LocalId) -> Place {
        self.aliases.get(&l).cloned().unwrap_or(Place {
            root: l,
            proj: vec![],
        })
    }

    pub fn text(&self, e: &Expr) -> String {
        place_text(self.cx, self.locals, e)
    }

    /// Uses of argument `e` that last for the whole call (`direct`) and those that happen
    /// while it is evaluated (`nested`).
    pub fn direct(&self, e: &mut Expr, direct: &mut Vec<Use>, nested: &mut Vec<Use>) {
        if let Some((place, mode)) = self.place_of(e) {
            if let Some(access) = access_of(mode) {
                let text = self.text(e);
                direct.push(Use {
                    place,
                    access,
                    span: e.span,
                    text,
                    captured: false,
                    capture: None,
                    identity: super::conflict::by_reference(self.cx, e.ty),
                    inside: false,
                    named: false,
                    grows: false,
                });
            }
            return self.index_operands(e, nested);
        }
        match &mut e.kind {
            E::Upcast(x) | E::Downcast(x) | E::WrapSome(x) | E::ToDyn { expr: x, .. } => {
                self.direct(x, direct, nested)
            }
            E::If { cond, then, els } => {
                self.nested(cond, nested);
                self.direct(then, direct, nested);
                self.direct(els, direct, nested);
            }
            // `xs.subarray(begin, end)` passed to a C or host function's buffer: the place is the
            // receiver `xs`, used with the receiver's own mode (`BorrowMut` for a written
            // buffer), and `begin` / `end` are evaluated while the argument is.
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Subarray),
                args,
            } => {
                if let Some((rest, [recv, begin])) = args.split_last_mut() {
                    self.direct(recv, direct, nested);
                    self.nested(begin, nested);
                    self.nested(rest, nested);
                }
            }
            E::Closure(def) => self.captures(*def, e.span, false, direct),
            _ => self.nested(e, nested),
        }
    }

    /// Index operands inside place `e` (`i` in `xs[i].f`) are evaluated, not passed.
    fn index_operands(&self, e: &mut Expr, nested: &mut Vec<Use>) {
        match &mut e.kind {
            E::Field { base, .. }
            | E::UnwrapSome(base, _)
            | E::UnwrapVariant { expr: base, .. }
            | E::Downcast(base) => self.index_operands(base, nested),
            E::Index { base, index, .. } => {
                self.nested(index, nested);
                self.index_operands(base, nested);
            }
            _ => {}
        }
    }

    /// Places mutated or moved anywhere inside `e` (assignments, modified arguments and moves of
    /// nested calls, closures that mutate or take captured variables).
    pub fn nested(&self, e: &mut Expr, out: &mut Vec<Use>) {
        let mut v = Nested {
            col: self,
            out,
            skip: FxHashSet::default(),
            shares: FxHashMap::default(),
            grows: FxHashSet::default(),
            lent: FxHashSet::default(),
        };
        visit::expr(e, &mut v);
    }

    /// Places mutated or moved anywhere in block `b` (see [`nested`](Self::nested)).
    pub fn nested_block(&self, b: &mut Block, out: &mut Vec<Use>) {
        let mut v = Nested {
            col: self,
            out,
            skip: FxHashSet::default(),
            shares: FxHashMap::default(),
            grows: FxHashSet::default(),
            lent: FxHashSet::default(),
        };
        visit::block(b, &mut v);
    }

    /// Places mutated or moved anywhere in `stmts` and the block value `value`.
    pub fn nested_stmts(&self, stmts: &mut [Stmt], value: Option<&mut Expr>, out: &mut Vec<Use>) {
        let mut v = Nested {
            col: self,
            out,
            skip: FxHashSet::default(),
            shares: FxHashMap::default(),
            grows: FxHashSet::default(),
            lent: FxHashSet::default(),
        };
        for s in stmts {
            visit::stmt(s, &mut v);
        }
        if let Some(e) = value {
            visit::expr(e, &mut v);
        }
    }

    /// The closure a call with `callee` runs, when it is a non-escaping one held in a local.
    pub fn held_call(&self, callee: &crate::hir::Callee) -> Option<DefId> {
        match callee {
            crate::hir::Callee::Indirect(c) => match c.kind {
                E::Local(l, _) => self.held.get(&l).copied(),
                _ => None,
            },
            _ => None,
        }
    }

    /// The variables closure `def` captures, as uses at `span` (only the mutating / moving
    /// captures when `mutating_only`).
    pub fn captures(&self, def: DefId, span: Span, mutating_only: bool, out: &mut Vec<Use>) {
        let Some(Def::Fn(c)) = &self.cx.defs[def.0 as usize] else {
            return;
        };
        for cap in &c.captures {
            let access = match cap.mode {
                PassMode::Copy => continue,
                PassMode::Borrow if mutating_only => continue,
                PassMode::Borrow => Access::Shared,
                PassMode::BorrowMut => Access::Unique,
                PassMode::Owned => Access::Move,
            };
            out.push(Use {
                place: self.root(cap.outer),
                access,
                span,
                text: self.locals[cap.outer.0 as usize].name.clone(),
                captured: true,
                capture: Some((def, cap.outer)),
                identity: false,
                inside: false,
                named: self.names && self.aliases.contains_key(&cap.outer),
                grows: false,
            });
        }
    }
}

/// Visitor behind [`Collector::nested`]. Only the outermost node of a place counts (its bases
/// carry derived modes), so bases are remembered in `skip` when their place is seen.
struct Nested<'c, 'a, 'm> {
    col: &'c Collector<'a, 'm>,
    out: &'c mut Vec<Use>,
    skip: FxHashSet<*const Expr>,
    /// Temporaries holding another reference to a place (`let t = share(h.b)`, how a write
    /// through a counted field is lowered: `h.b.length = 0`): a write through one is a write of
    /// the place.
    shares: FxHashMap<LocalId, (Place, String)>,
    /// The arrays `push` calls add to (`Use::grows`).
    grows: FxHashSet<*const Expr>,
    /// The class instances lent to a function that changes them (`Use::inside`). It gets the
    /// object, not the place: what it assigns to its parameter stays there.
    lent: FxHashSet<*const Expr>,
}

impl Nested<'_, '_, '_> {
    fn skip_bases(&mut self, e: &Expr) {
        if let E::Field { base, .. }
        | E::Index { base, .. }
        | E::UnwrapSome(base, _)
        | E::UnwrapVariant { expr: base, .. }
        | E::Downcast(base) = &e.kind
        {
            self.skip.insert(&**base as *const Expr);
        }
    }

    fn record(&mut self, e: &Expr, mut place: Place, access: Access) {
        let mut text = self.col.text(e);
        // A write through the other reference writes the place; moving the reference out
        // takes only that reference.
        let through = (access == Access::Unique)
            .then(|| self.shares.get(&place.root))
            .flatten();
        // Only a write to the shared value itself (`t.length = 0`) changes what it holds; a write
        // to a place under it (`t.vs = mk()`) replaces that place, as a plain write does.
        let inside = through.is_some() && place.proj.is_empty()
            || access == Access::Unique && self.lent.contains(&(e as *const Expr));
        if let Some((p, shown)) = through {
            if place.proj.is_empty() {
                text = shown.clone();
            }
            let mut full = p.clone();
            full.proj.extend(place.proj);
            place = full;
        }
        self.out.push(Use {
            place,
            access,
            span: e.span,
            text,
            captured: false,
            capture: None,
            identity: false,
            inside,
            named: self.col.is_name(e),
            grows: self.grows.contains(&(e as *const Expr)),
        });
    }
}

impl VisitMut for Nested<'_, '_, '_> {
    fn stmt(&mut self, s: &mut Stmt) {
        if let crate::hir::StmtKind::Let {
            local,
            init: Some(init),
        } = &s.kind
        {
            if let E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share),
                args,
            } = &init.kind
            {
                if let Some(a) = args.first() {
                    if let Some((p, _)) = self.col.place_of(a) {
                        self.shares.insert(*local, (p, self.col.text(a)));
                    }
                }
            }
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if self.skip.remove(&(e as *const Expr)) {
            return self.skip_bases(e);
        }
        if let E::Call { callee, args } = &e.kind {
            if !matches!(callee, Callee::Intrinsic(_)) {
                let cx = self.col.cx;
                for mut a in args.iter().filter(|a| cx.class_of(a.ty).is_some()) {
                    // The same object, seen as its base class.
                    while let E::Upcast(x) = &a.kind {
                        a = x;
                    }
                    self.lent.insert(a as *const Expr);
                }
            }
        }
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                if let Some((p, _)) = self.col.place_of(place) {
                    self.record(place, p, Access::Unique);
                    self.skip.insert(&**place as *const Expr);
                }
            }
            E::Closure(def) => self.col.captures(*def, e.span, true, self.out),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::ArrayPush),
                args,
            } => {
                let cx = self.col.cx;
                if let Some(a) = args.first().filter(
                    |a| matches!(cx.ty.kind(a.ty), TyKind::Array(t) if cx.class_of(*t).is_some()),
                ) {
                    self.grows.insert(a as *const Expr);
                }
            }
            E::Call { callee, .. } if self.col.held_call(callee).is_some() => {
                if let Some(c) = self.col.held_call(callee) {
                    self.col.captures(c, e.span, true, self.out);
                }
            }
            _ => {
                if let Some((p, mode)) = self.col.place_of(e) {
                    if matches!(mode, UseMode::BorrowMut | UseMode::Move) {
                        let access = access_of(mode).expect("ICE: mutating use has an access");
                        self.record(e, p, access);
                    }
                    self.skip_bases(e);
                }
            }
        }
    }
}

/// A place as the message names it: `` `x.f` ``, or for a parameter of a wrapper the compiler
/// made (`#arg0`, a function adapted to a function type, `callback_wrap.rs`), which the program
/// never named, its position: "argument 1", "`.f` of argument 1".
pub(super) fn shown(text: &str) -> String {
    let Some(rest) = text.strip_prefix("#arg") else {
        return format!("`{text}`");
    };
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let Ok(n) = rest[..digits].parse::<usize>() else {
        return format!("`{text}`");
    };
    match &rest[digits..] {
        "" => format!("argument {}", n + 1),
        part => format!("`{part}` of argument {}", n + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::shown;

    #[test]
    fn wrapper_params_by_position() {
        assert_eq!(shown("vnode"), "`vnode`");
        assert_eq!(shown("a.items"), "`a.items`");
        assert_eq!(shown("#arg0"), "argument 1");
        assert_eq!(shown("#arg1.dom"), "`.dom` of argument 2");
        assert_eq!(shown("#args"), "`#args`");
    }
}
