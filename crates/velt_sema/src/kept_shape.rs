//! A body as an edit of its literals and plain expressions leaves it (`crate::kept_literals`): the text two versions
//! of it are compared by, and what was taken out of it.

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Conversion, DefId, Expr, ExprKind as E, Intrinsic, Lit, Stmt, StmtKind as S,
    TyKind,
};
use crate::kept_literals::{hidden_place, Body};
use crate::kept_plain::{Given, Plain};
use crate::visit::VisitMut;

/// A body apart from its free literals and positions, which are listed in its order.
pub(crate) struct Shape {
    pub text: String,
    pub spans: Vec<Span>,
    pub lits: Vec<(Span, Lit)>,
    /// The module variables it reads, one entry for each time, and those it reads where a literal
    /// would be free.
    pub read: Vec<DefId>,
    pub read_freely: Vec<DefId>,
    /// The plain expressions, where they are asked for, and the plain values of optional fields.
    pub plain: Vec<Expr>,
    pub given: Vec<Given>,
}

impl Shape {
    /// `None` when it names a type not among the first `types`. `plain`: without its plain expressions too.
    pub fn of(cx: &Ctx, f: &Body, types: usize, plain: bool) -> Option<Shape> {
        let whole = f;
        let mut f = f.clone();
        let mut read = vec![];
        let mut reads = |e: &Expr| {
            if let E::Global(d) = e.kind {
                read.push(d);
            }
        };
        match &f {
            Body::Fn(f) => crate::visit_ref::exprs(&f.body.block, &mut reads),
            Body::Init(e) => crate::visit_ref::exprs_in(e, &mut reads),
        }
        let mut free = Free {
            cx,
            lits: vec![],
            read: vec![],
            numbers: false,
            given: vec![],
            plain: plain.then(|| {
                let of = match whole {
                    Body::Fn(f) => Some(f),
                    Body::Init(_) => None,
                };
                (Plain { cx, of }, vec![])
            }),
        };
        match &mut f {
            Body::Fn(f) => {
                if let Some(v) = &mut f.body.block.value {
                    free.take(v);
                }
                crate::visit::block(&mut f.body.block, &mut free);
            }
            // Its own value too: the bodies that read it are in the edit (`Shape::read_freely`).
            Body::Init(e) => {
                free.take(e);
                crate::visit::expr(e, &mut free);
            }
        }
        let (lits, read_freely) = (free.lits, free.read);
        let plain = free.plain.map_or(vec![], |(_, found)| found);
        let given = free.given;
        // The names of hidden locals have a position in them.
        let mut named = vec![];
        if let Body::Fn(f) = &mut f {
            for l in &mut f.body.locals {
                if let Some((head, lo, tail)) = hidden_place(&l.name) {
                    named.push(Span {
                        lo,
                        hi: lo,
                        ..f.span
                    });
                    l.name = format!("{head}{tail}");
                }
            }
        }
        let (text, mut spans) = cut_spans(&format!("{f:?}"))?;
        spans.extend(named);
        let known = |n: &str| {
            let end = n.find(')')?;
            Some(n[..end].parse::<usize>().ok()? < types)
        };
        let all = text.split("TyId(").skip(1).all(|n| known(n) == Some(true));
        all.then_some(Shape {
            text,
            spans,
            lits,
            read,
            read_freely,
            plain,
            given,
        })
    }
}

/// `text`, `Debug` output, without its positions, and these in order.
pub(crate) fn cut_spans(text: &str) -> Option<(String, Vec<Span>)> {
    const START: &str = "Span { file: FileId(";
    let (mut out, mut spans) = (String::with_capacity(text.len()), vec![]);
    let mut rest = text;
    while let Some(at) = rest.find(START) {
        out.push_str(&rest[..at]);
        out.push('@');
        let (span, after) = rest[at + START.len()..].split_once(" }")?;
        let (file, span) = span.split_once("), lo: ")?;
        let (lo, hi) = span.split_once(", hi: ")?;
        spans.push(Span {
            file: velt_common::FileId(file.parse().ok()?),
            lo: lo.parse().ok()?,
            hi: hi.parse().ok()?,
        });
        rest = after;
    }
    out.push_str(rest);
    Some((out, spans))
}

/// What of a call's arguments is free.
enum Taken {
    All,
    Numbers,
}

/// Lists the free literals (module docs) of a body and blanks them.
struct Free<'a, 'm> {
    cx: &'a Ctx<'m>,
    lits: Vec<(Span, Lit)>,
    /// The module variables read where a literal would be free.
    read: Vec<DefId>,
    /// Only numbers are free where it is ([`Self::numbers`]).
    numbers: bool,
    /// Takes the plain expressions too: those found.
    plain: Option<(Plain<'a, 'm>, Vec<Expr>)>,
    given: Vec<Given>,
}

impl Free<'_, '_> {
    /// `e` is a value only the running program sees: takes the literal it is, or gives.
    fn take(&mut self, e: &mut Expr) {
        if self.takes_plain(e) {
            return;
        }
        match &mut e.kind {
            E::Lit(Lit::Str(_)) | E::Global(_) if self.numbers => {}
            // A program that has this text anywhere is another one (`names_cause`).
            E::Lit(Lit::Str(s)) if s == crate::names_cause::CAUSE => {}
            E::Lit(l @ (Lit::Int(_) | Lit::Float(_) | Lit::Str(_))) => {
                let blank = match l {
                    Lit::Int(_) => Lit::Int(velt_common::U128::new(0)),
                    Lit::Float(_) => Lit::Float(0.0),
                    _ => Lit::Str(String::new()),
                };
                self.lits.push((e.span, std::mem::replace(l, blank)));
            }
            E::Global(d) => self.read.push(*d),
            // As a member of a union (a text among an element's children).
            E::Variant { args, .. } => args.iter_mut().for_each(|x| self.take(x)),
            E::WrapSome(x)
            | E::Upcast(x)
            | E::ToDyn { expr: x, .. }
            | E::Cast(x)
            | E::Unary { expr: x, .. } => self.take(x),
            E::If { then, els, .. } => {
                self.take(then);
                self.take(els);
            }
            // `??` among them.
            E::Match { arms, .. } => arms.iter_mut().for_each(|a| self.take(&mut a.body)),
            E::Block(Block { value: Some(x), .. }) => self.take(x),
            _ => {}
        }
    }

    /// Takes `e` as a whole, if it is a plain expression and they are asked for.
    fn takes_plain(&mut self, e: &mut Expr) -> bool {
        match &mut self.plain {
            Some((plain, found)) if !self.numbers && plain.is(e) => {
                found.push(e.clone());
                e.kind = E::Lit(Lit::Unit);
                true
            }
            _ => false,
        }
    }

    /// Takes the plain values the object literal `e` gives its optional fields, and those it leaves out.
    fn takes_given(&mut self, e: &mut Expr) {
        let (Some((plain, _)), literal) = (&self.plain, e.span) else {
            return;
        };
        let E::AdtLit {
            def,
            fields,
            converted: Conversion::No,
            spread: None,
            ..
        } = &mut e.kind
        else {
            return;
        };
        if crate::layout_merge::shares_layout(self.cx, *def) {
            return;
        }
        let n = fields.len();
        for (at, x) in fields.iter_mut().enumerate() {
            if !plain.is_given(x) {
                continue;
            }
            let blank = Expr {
                kind: E::Lit(Lit::Unit),
                ty: x.ty,
                span: literal,
            };
            self.given.push(Given {
                literal,
                def: *def,
                fields: n,
                at,
                value: std::mem::replace(x, blank),
            });
        }
    }

    /// [`Self::takes_plain`] of a condition. One that is always true or false says what runs.
    fn condition(&mut self, e: &mut Expr) {
        let mut says = false;
        crate::visit_ref::exprs_in(e, &mut |e| says |= matches!(e.kind, E::Lit(Lit::Bool(_))));
        if !says && !matches!(e.kind, E::Lit(_)) {
            self.takes_plain(e);
        }
    }

    /// Is `d` a function of std's whose arguments nothing after the check reads a number of, but
    /// whether it is in the range the function takes ([`std_passes`])? What the check makes of one is
    /// in the body, which is compared. The passes after it read numbers as an
    /// index and as what an intrinsic is given, and texts anywhere: a name, a key, a format.
    fn numbers(&self, d: DefId) -> bool {
        self.cx.try_fn(d).is_some_and(|f| {
            let std = self.cx.modules[f.module].is_std;
            std && f.intrinsic.is_none() && f.kind != crate::defs::FnKind::Extern
        })
    }

    /// Of a call that a table of methods answers (`kit.signal(0)`): what of its arguments, but for the object
    /// itself, is free. Whichever method it is runs as any other's body does, as a function value's: what the
    /// compiler does itself is in no table. A text may still be a key or a name to a method of std's.
    fn by_table(&self, callee: &Callee, object: &Expr) -> Option<Taken> {
        let module = match (callee, self.cx.ty.kind(object.ty)) {
            (Callee::Virtual { .. }, _) => {
                let (class, _) = self.cx.class_of(object.ty)?;
                self.cx.adt(class)?.module
            }
            (Callee::Dyn { .. }, TyKind::Dyn(d, _)) => self.cx.iface(*d)?.module,
            _ => return None,
        };
        let own = !self.cx.modules[module].is_std && !self.cx.is_generated_module(module);
        Some(match own {
            true => Taken::All,
            false => Taken::Numbers,
        })
    }

    /// Does nothing in the compiler read the arguments of a call of `d`? Not true of std's
    /// functions, some of which are given keys, names and formats.
    fn own(&self, d: DefId) -> bool {
        self.cx.try_fn(d).is_some_and(|f| {
            let m = &self.cx.modules[f.module];
            !m.is_std && !self.cx.is_generated_module(f.module)
        })
    }
}

impl VisitMut for Free<'_, '_> {
    fn stmt(&mut self, s: &mut Stmt) {
        if let S::Let { init: Some(e), .. } | S::Return(Some(e)) = &mut s.kind {
            self.take(e);
        }
        if let S::If { cond, .. } | S::While { cond, .. } = &mut s.kind {
            self.condition(cond);
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        self.takes_given(e);
        match &mut e.kind {
            E::If { cond, .. } => self.condition(cond),
            // `a === b` of values that may be none: which member each is, then the comparison.
            E::Match { arms, .. } if self.plain.is_some() => {
                for a in arms {
                    if matches!(self.cx.ty.kind(a.body.ty), TyKind::Bool) {
                        self.takes_plain(&mut a.body);
                    }
                }
            }
            E::Logical { lhs, rhs, .. } => {
                self.condition(lhs);
                self.condition(rhs);
            }
            E::Binary { lhs, rhs, .. } => {
                self.take(lhs);
                self.take(rhs);
            }
            E::Assign { value, .. } | E::CompoundAssign { value, .. } => self.take(value),
            // (One of a type parameter's methods is a direct call once the type is known.)
            E::Call {
                callee: callee @ (Callee::Virtual { .. } | Callee::Dyn { .. }),
                args,
            } => {
                let Some((object, given)) = args.split_first_mut() else {
                    return;
                };
                if let Some(free) = self.by_table(callee, object) {
                    self.numbers = matches!(free, Taken::Numbers);
                    given.iter_mut().for_each(|a| self.take(a));
                    self.numbers = false;
                }
            }
            E::Call { callee, args } => {
                self.numbers = matches!(callee, Callee::Def(d, _) if self.numbers(*d));
                let free = match callee {
                    _ if self.numbers => true,
                    Callee::Def(d, _) => self.own(*d),
                    Callee::Intrinsic(i) => match i {
                        Intrinsic::StrConcat
                        | Intrinsic::ToString
                        | Intrinsic::TemplateToString
                        | Intrinsic::ConcatToString => true,
                        // A first argument with a `%` is a format, whose shape is compiled.
                        Intrinsic::Print | Intrinsic::PrintErr => !args
                            .iter()
                            .any(|a| matches!(&a.kind, E::Lit(Lit::Str(s)) if s.contains('%'))),
                        _ => false,
                    },
                    // Whatever function it is runs as any other's body does: what the compiler does
                    // itself, reading what it is given, is no value (`body/expr/fn_refs.rs`), and a
                    // function of std's that a call by its name treats so has a body as a value.
                    Callee::Indirect(_) => true,
                    _ => false,
                };
                if free {
                    args.iter_mut().for_each(|a| self.take(a));
                }
                self.numbers = false;
            }
            E::AdtLit { fields: xs, .. }
            | E::ArrayLit(xs)
            | E::Tuple(xs)
            | E::Variant { args: xs, .. } => xs.iter_mut().for_each(|x| self.take(x)),
            E::New { def, args, .. } => {
                let ctor = self.cx.adt(*def).and_then(|a| a.ctor);
                if ctor.is_some_and(|c| self.own(c)) {
                    args.iter_mut().for_each(|a| self.take(a));
                }
            }
            _ => {}
        }
    }
}
