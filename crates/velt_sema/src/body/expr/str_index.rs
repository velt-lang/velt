//! `s[i]` past the end of a string is `undefined`, as in JavaScript (#5783). TypeScript types the
//! read `string`, and so does Velt: it compiles to `charAt`, which gives `""` there. In range the
//! read is never `""`, so where the program can tell `undefined` from a string, the read is tested
//! for `""`: where `undefined` fits the expected type, in `=== undefined`, `??`, `?.` and `typeof`,
//! printed, in text, and in a literal printed or given to `JSON.stringify`. Everywhere else (`s[i]
//! === "a"`, `f(s[i])`) the read keeps `charAt`'s code.
//!
//! A variable whose every value is such a read (`const c = s[i]`; `let c = s[0]` that only
//! `c = s[k]` assigns) is tested the same way (`Frame::index_reads`). A read that passes a
//! parameter, a result or a field typed `string` is `""` from there on. std's own code keeps
//! `charAt`'s meaning.

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast;

use crate::body::places::set_place_mode;
use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, LocalId, Nothing, TyId};

/// The reads `s[i]` of the function being checked (`FnCx::index_reads`).
#[derive(Default)]
pub(crate) struct IndexReads {
    /// Those checked so far.
    reads: FxHashSet<Span>,
    /// The one being converted is known to be in range.
    present: bool,
    /// The values of the literals being printed or given to `JSON.stringify`.
    shown: Vec<Span>,
    /// Where a variable is known to be a character: the right side of `c >= "0" && …`.
    there: Vec<(Span, LocalId)>,
    /// The optional chain being checked may give `undefined` where its object is missing.
    pub(super) chain: bool,
    /// The same for an array's element past the end, also where the chain is the object of an
    /// outer link that takes it (`xs[i]?.up` in `xs[i]?.up?.v`: `link`).
    pub(super) chain_past_end: bool,
    /// The optional chain that is the object of such an outer link.
    pub(super) link: Option<velt_common::Span>,
    /// The element read that is `undefined` past the end: one that ends an optional chain whose
    /// object may be missing (`xs?.[i]`, `o?.xs[i]`), whose type has `undefined`, or one that is
    /// only asked for being there (`asks_for_element`).
    pub(super) open: Option<velt_common::Span>,
    /// Is `open` one that is asked for (`past_end`), whose test may be written out?
    pub(super) asked: bool,
    /// The reads that are the value of an expression asked for being there (`past_end`).
    pub(super) values: FxHashSet<Span>,
}

impl FnCx<'_, '_> {
    /// Notes that `read` is an `s[i]`.
    pub(super) fn note_index_read(&mut self, read: &hir::Expr) {
        if read.ty == self.cx.ty.str_ && !self.cx.modules[self.module].is_std {
            self.index_reads.reads.insert(read.span);
        }
    }

    /// Notes a variable `local` declared as `v` from `init` whose every value is an `s[i]`.
    pub(crate) fn note_index_local(
        &mut self,
        local: LocalId,
        v: &ast::VarDecl,
        init: Option<&hir::Expr>,
    ) {
        let str_ = self.cx.ty.str_;
        let Some(read) = init.filter(|h| self.maybe_missing(h)) else {
            return;
        };
        if self.f.locals[local.0 as usize].ty != str_ {
            return;
        }
        let (ast::PatternKind::Ident(name), Some(e)) = (&v.pattern.kind, &v.init) else {
            return;
        };
        let only_reads = match v.kind {
            ast::VarKind::Const => true,
            ast::VarKind::Let => {
                !self.f.closure_assigned.contains_key(&name.name)
                    && match self.f.assign_ends.get(&name.name) {
                        Some(a) => {
                            a.indexed.is_some()
                                && a.indexed == indexed_path(e)
                                && self.reads_plain_string(read)
                        }
                        None => true,
                    }
            }
            _ => false,
        };
        if only_reads {
            self.f.index_reads.insert(local);
        }
    }

    /// Is the `s[i]` `read` one of a string whose declaration says `string`? Every other `s[k]`
    /// of it is one then; a union narrowed to a string may be an array at another.
    fn reads_plain_string(&self, read: &hir::Expr) -> bool {
        let H::Call { args, .. } = &read.kind else {
            return false;
        };
        let mut e = match args.first() {
            Some(e) if e.ty == self.cx.ty.str_ => e,
            _ => return false,
        };
        while let H::Field { base, .. } = &e.kind {
            e = base;
        }
        match &e.kind {
            H::Local(l, _) => self.f.locals[l.0 as usize].ty == e.ty,
            H::Global(_) => true,
            _ => false,
        }
    }

    /// `check` of the right side of `lhs && rhs`, where a variable that `lhs` shows to be a
    /// character ([`shown_there`]) needs no test, unless `rhs` assigns it.
    pub(super) fn with_shown_there<R>(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        check: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let mark = self.index_reads.there.len();
        let mut sides = (!self.f.index_reads.is_empty()).then_some((lhs, rhs));
        while let Some((lhs, rhs)) = sides.take() {
            let mut names = vec![];
            shown_there(lhs, &mut names);
            let assigned = match names.is_empty() {
                true => Default::default(),
                false => crate::body::assign_ends::assignment_ends(&[], [rhs]),
            };
            for id in names.iter().filter(|id| !assigned.contains_key(&id.name)) {
                if let Some(l) = self.lookup_local(&id.name, id.span) {
                    self.index_reads.there.push((rhs.span, l));
                }
            }
            // `a && b && c` is `(a && b) && c`.
            if let ast::ExprKind::Binary {
                op: ast::BinaryOp::And,
                lhs,
                rhs,
            } = &super::object_builtins::strip_parens(lhs).kind
            {
                sides = Some((lhs, rhs));
            }
        }
        let r = check(self);
        self.index_reads.there.truncate(mark);
        r
    }

    /// May `h` be an `s[i]` past the end, which `""` stands for? A choice may (`c ? s[i] : "x"`)
    /// when neither branch can be a real `""`.
    pub(crate) fn maybe_missing(&self, h: &hir::Expr) -> bool {
        if self.index_reads.present || h.ty != self.cx.ty.str_ {
            return false;
        }
        match &h.kind {
            H::Local(l, _) => {
                let at = h.span;
                self.f.index_reads.contains(l)
                    && !(self.index_reads.there.iter())
                        .any(|(s, x)| x == l && s.file == at.file && s.lo <= at.lo && at.hi <= s.hi)
            }
            H::Call { .. } => self.index_reads.reads.contains(&h.span),
            H::If { then, els, .. } => {
                let text =
                    |e: &hir::Expr| matches!(&e.kind, H::Lit(hir::Lit::Str(s)) if !s.is_empty());
                let (a, b) = (self.maybe_missing(then), self.maybe_missing(els));
                (a || b) && (a || text(then)) && (b || text(els))
            }
            _ => false,
        }
    }

    /// May `h`, checked from `e`, be missing, where `e` is not an `s[i]` whose test is made of its
    /// index (never_null.rs `element_test`): a variable, `s?.[i]`, a choice?
    pub(super) fn missing_untested(&self, h: &hir::Expr, e: &ast::Expr) -> bool {
        let index = super::object_builtins::strip_parens(e);
        let tested = matches!(
            &index.kind,
            ast::ExprKind::Index {
                optional: false,
                ..
            }
        );
        self.maybe_missing(h) && !tested
    }

    /// Does `exp` tell a missing `h` from a string: does it hold `undefined`?
    pub(super) fn missing_fits(&self, h: &hir::Expr, exp: TyId) -> bool {
        h.ty != exp && self.maybe_missing(h) && self.takes_nothing(exp)
    }

    /// Is `undefined` a value of `t`?
    pub(super) fn takes_nothing(&self, t: TyId) -> bool {
        self.cx.dynamic(t).is_some() || self.cx.ty.nothing_of(t).is_some_and(Nothing::has_undefined)
    }

    /// `h` ([`maybe_missing`](Self::maybe_missing)) as an `exp`, `undefined` where it is missing.
    pub(super) fn missing_as(&mut self, h: hir::Expr, exp: TyId) -> Result<hir::Expr, hir::Expr> {
        let span = h.span;
        let (stmts, test, value) = self.missing_test(h);
        // Not missing: converted as any string.
        let outer = std::mem::replace(&mut self.index_reads.present, true);
        let value = self.try_coerce(value, exp);
        self.index_reads.present = outer;
        let value = value?;
        let undefined = match self.cx.dynamic(exp) {
            Some(_) => {
                let t = self.cx.ty.option_of(self.cx.ty.str_, Nothing::Undefined);
                let u = self.nothing_value(Nothing::Undefined, t, span);
                self.try_coerce(u, exp)?
            }
            None => self.nothing_value(Nothing::Undefined, exp, span),
        };
        let e = self.if_shown(test, undefined, value);
        Ok(self.with_temps_value(stmts, e))
    }

    /// `h` as a `string | undefined` where it may be missing, else `h`.
    pub(crate) fn missing_option(&mut self, h: hir::Expr) -> hir::Expr {
        if !self.maybe_missing(&h) {
            return h;
        }
        let t = self.cx.ty.option_of(self.cx.ty.str_, Nothing::Undefined);
        self.missing_as(h, t).unwrap_or_else(|h| h)
    }

    /// `h` as JavaScript writes it in text: `undefined` where it is missing.
    pub(crate) fn missing_text(&mut self, h: hir::Expr) -> hir::Expr {
        if !self.maybe_missing(&h) {
            return h;
        }
        let word = self.str_lit("undefined", h.span);
        let (stmts, test, value) = self.missing_test(h);
        let e = self.if_shown(test, word, value);
        self.with_temps_value(stmts, e)
    }

    /// `h === undefined` (`is_eq`) or `h !== undefined` of a variable that may be missing.
    pub(super) fn missing_compare(&mut self, h: hir::Expr, is_eq: bool, span: Span) -> hir::Expr {
        let (stmts, test, _) = self.missing_test(h);
        let e = self.negated(test, !is_eq, span);
        self.with_temps_value(stmts, e)
    }

    /// `l op r` where `""` would compare otherwise than the `undefined` it stands for: `s[i] < x`
    /// and `x > s[i]` (`undefined` is before nothing), `s[i] >= ""` and `s[i] === ""`.
    pub(super) fn missing_order(
        &mut self,
        op: ast::BinaryOp,
        l: hir::Expr,
        r: hir::Expr,
        span: Span,
    ) -> Result<hir::Expr, Box<(hir::Expr, hir::Expr)>> {
        use ast::BinaryOp as B;
        let empty = |h: &hir::Expr| matches!(&h.kind, H::Lit(hir::Lit::Str(s)) if s.is_empty());
        let bop = match op {
            B::Lt => hir::BinOp::Lt,
            B::LtEq => hir::BinOp::LtEq,
            B::Gt => hir::BinOp::Gt,
            B::GtEq => hir::BinOp::GtEq,
            B::Eq | B::NotEq if self.maybe_missing(&l) && empty(&r) => {
                return Ok(self.constant_test(l, op == B::NotEq, span));
            }
            B::Eq | B::NotEq if self.maybe_missing(&r) && empty(&l) => {
                return Ok(self.constant_test(r, op == B::NotEq, span));
            }
            _ => return Err(Box::new((l, r))),
        };
        // `""` is before every other string and equal to itself.
        let left = match op {
            B::Lt | B::LtEq => !(op == B::LtEq && empty(&l)),
            _ => op == B::GtEq && empty(&r),
        };
        let moves = left && crate::effects::may_change_memory(&r);
        if !self.maybe_missing(if left { &l } else { &r }) || moves {
            return Err(Box::new((l, r)));
        }
        let b = self.cx.ty.bool_;
        let mut stmts = vec![];
        // The other operand is evaluated once, in its place.
        let other = |s: &mut Self, h: hir::Expr, stmts: &mut Vec<hir::Stmt>| match h.kind {
            H::Lit(_) | H::Local(..) => h,
            _ => {
                let (ty, at) = (h.ty, h.span);
                let name = format!("#order{}", s.f.locals.len());
                let l = s.bind_temp(&name, h, stmts);
                s.mk(H::Local(l, hir::UseMode::Borrow), ty, at)
            }
        };
        let (test, mut l, mut r) = match left {
            true => {
                let (read, test, l) = self.missing_test(l);
                stmts.extend(read);
                (test, l, other(self, r, &mut stmts))
            }
            false => {
                let l = other(self, l, &mut stmts);
                let (read, test, r) = self.missing_test(r);
                stmts.extend(read);
                (test, l, r)
            }
        };
        for h in [&mut l, &mut r] {
            set_place_mode(h, hir::UseMode::Borrow);
        }
        let kind = H::Binary {
            op: bop,
            lhs: Box::new(l),
            rhs: Box::new(r),
        };
        let compared = self.mk(kind, b, span);
        // `""` is before every other string, so the test is only made where the comparison
        // holds: most characters of a text pay for it only then.
        let there = self.negated(test, true, span);
        let no = self.bool_lit(false, span);
        let e = self.if_shown(compared, there, no);
        Ok(self.with_temps_value(stmts, e))
    }

    /// `const [a, , b] = s` of a string: its characters, `undefined` past the end. Each name is
    /// a `string`, `""` where it is missing (module docs).
    pub(crate) fn string_pattern_decl(
        &mut self,
        v: &ast::VarDecl,
        init: hir::Expr,
        out: &mut Vec<hir::Stmt>,
    ) -> Result<(), hir::Expr> {
        use ast::PatternKind as P;
        let P::Array { elems, rest: None } = &v.pattern.kind else {
            return Err(init);
        };
        let names = (elems.iter()).all(|p| matches!(p.kind, P::Ident(_) | P::Wildcard));
        if init.ty != self.cx.ty.str_ || !names || self.cx.modules[self.module].is_std {
            return Err(init);
        }
        let span = init.span;
        let chars = self.destructured(&v.pattern, init);
        let tmp = ast::Ident {
            name: format!("#d{}", self.f.locals.len()),
            span,
        };
        self.hidden_local(tmp.clone(), chars, false, out);
        let mk = super::super::pattern_defaults::mk;
        for (i, p) in elems.iter().enumerate() {
            let P::Ident(name) = &p.kind else { continue };
            let at = || {
                let lit = ast::Lit::Int {
                    value: i as _,
                    suffix: None,
                };
                Box::new(mk(ast::ExprKind::Lit(lit), span))
            };
            let read = |kind| Box::new(mk(kind, span));
            let list = || read(ast::ExprKind::Ident(tmp.clone()));
            let length = ast::ExprKind::Member {
                object: list(),
                prop: ast::Ident {
                    name: "length".into(),
                    span,
                },
                optional: false,
            };
            let test = ast::ExprKind::Binary {
                op: ast::BinaryOp::Lt,
                lhs: at(),
                rhs: read(length),
            };
            let element = ast::ExprKind::Index {
                object: list(),
                index: at(),
                more: vec![],
                optional: false,
            };
            let value = ast::ExprKind::Cond {
                cond: read(test),
                then: read(element),
                els: read(ast::ExprKind::Lit(ast::Lit::Str(String::new()))),
            };
            let one = ast::VarDecl {
                pattern: p.clone(),
                ty: None,
                init: Some(mk(value, span)),
                ..v.clone()
            };
            self.var_decl(&one, p.span, out);
            let unassigned = !self.f.assign_ends.contains_key(&name.name)
                && !self.f.closure_assigned.contains_key(&name.name);
            if let Some(l) = self.declared_local(&name.name).filter(|_| unassigned) {
                self.f.index_reads.insert(l);
            }
        }
        Ok(())
    }

    /// The test for a missing `h`, and `h` itself once it is not: a variable is read twice, any
    /// other read is bound to a temporary (by the statements).
    fn missing_test(&mut self, h: hir::Expr) -> (Vec<hir::Stmt>, hir::Expr, hir::Expr) {
        let (str_, b, span) = (h.ty, self.cx.ty.bool_, h.span);
        let mut stmts = vec![];
        let value = match h.kind {
            H::Local(..) => h,
            _ => {
                let name = format!("#unit{}", self.f.locals.len());
                let l = self.bind_temp(&name, h, &mut stmts);
                self.read_temp(l, str_, span)
            }
        };
        let mut read = value.clone();
        set_place_mode(&mut read, hir::UseMode::Borrow);
        let empty = self.str_lit("", span);
        let compared = self.eq(read.clone(), empty, b);
        // A character in the string's own bytes has its length in the last one (rt_abi.md
        // "Strings"): one test says it is there. Anything else is compared.
        let word = self.cx.ty.u64;
        let last = self.intrinsic(hir::Intrinsic::StrWord2, vec![read], word, span);
        let len = self.mk(H::Lit(hir::Lit::Int(0x1f << 56)), word, span);
        let kind = H::Binary {
            op: hir::BinOp::BitAnd,
            lhs: Box::new(last),
            rhs: Box::new(len),
        };
        let len = self.mk(kind, word, span);
        let zero = self.mk(H::Lit(hir::Lit::Int(0)), word, span);
        let inline_none = self.eq(len, zero, b);
        let no = self.bool_lit(false, span);
        let test = self.if_shown(inline_none, compared, no);
        (stmts, test, value)
    }

    /// `l == r`, a `bool` (`b`).
    fn eq(&mut self, l: hir::Expr, r: hir::Expr, b: TyId) -> hir::Expr {
        let span = l.span;
        let kind = H::Binary {
            op: hir::BinOp::Eq,
            lhs: Box::new(l),
            rhs: Box::new(r),
        };
        self.mk(kind, b, span)
    }

    /// `place += h` for a string variable `place` and an `h` that may be missing: `h` or
    /// `undefined` appended, each in a branch of its own, so no text is made to choose between
    /// them. `Err(h)` for any other two, or where evaluating `h` may change the variable.
    pub(super) fn append_missing(
        &mut self,
        place: &hir::Expr,
        h: hir::Expr,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let quiet = match &h.kind {
            H::Call { args, .. } => !args.iter().any(crate::effects::may_change_memory),
            _ => true,
        };
        if !matches!(place.kind, H::Local(..)) || !self.maybe_missing(&h) || !quiet {
            return Err(h);
        }
        let unit = self.cx.ty.unit;
        let word = self.str_lit("undefined", span);
        let (stmts, test, value) = self.missing_test(h);
        let mut append = |text: hir::Expr| {
            let cur = self.place_read(place, crate::body::Want::Borrow);
            let kind = H::Assign {
                place: Box::new(place.clone()),
                value: Box::new(self.concat(cur, text, span)),
            };
            self.mk(kind, unit, span)
        };
        let (missing, there) = (append(word), append(value));
        let e = self.if_shown(test, missing, there);
        Ok(self.with_temps_value(stmts, e))
    }

    /// `test ? then : els`, of `els`'s type.
    fn if_shown(&mut self, test: hir::Expr, then: hir::Expr, els: hir::Expr) -> hir::Expr {
        let (ty, span) = (els.ty, els.span);
        let kind = H::If {
            cond: Box::new(test),
            then: Box::new(then),
            els: Box::new(els),
        };
        self.mk(kind, ty, span)
    }

    /// `h`, checked from the expression at `at`: a `string | undefined` where it may be missing
    /// in a literal that is shown ([`shown_literal`](Self::shown_literal)).
    pub(super) fn shown_value(&mut self, h: hir::Expr, at: Span) -> hir::Expr {
        match self.index_reads.shown.contains(&at) {
            true => self.missing_option(h),
            false => h,
        }
    }

    /// `check` of the call `e`, with the values of a literal given to `JSON.stringify` there.
    pub(super) fn with_json_value<R>(
        &mut self,
        e: &ast::Expr,
        check: impl FnOnce(&mut Self) -> R,
    ) -> R {
        match json_value(e) {
            Some(value) => self.shown_literal(value, check),
            None => check(self),
        }
    }

    /// `check` of `e`, printed or given to `JSON.stringify`: an `s[i]` written in the literals
    /// that `e` is may be `undefined` there (`{ c: s[7] }`).
    pub(crate) fn shown_literal<R>(
        &mut self,
        e: &ast::Expr,
        check: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let mark = self.index_reads.shown.len();
        shown_values(e, false, &mut self.index_reads.shown);
        let r = check(self);
        self.index_reads.shown.truncate(mark);
        r
    }
}

/// The names `e` shows to hold a character when it is true: `c === "a"`, `c >= "0"`, `"0" <= c`,
/// `c !== undefined`, or `c` itself, also of the sides of `&&`.
fn shown_there<'a>(e: &'a ast::Expr, out: &mut Vec<&'a ast::Ident>) {
    use ast::{BinaryOp as B, ExprKind as E};
    let text = |e: &ast::Expr| matches!(&e.kind, E::Lit(ast::Lit::Str(s)) if !s.is_empty());
    let nothing = |e: &ast::Expr| matches!(e.kind, E::Lit(ast::Lit::Undefined));
    match &e.kind {
        E::Paren(x) => shown_there(x, out),
        E::Ident(id) => out.push(id),
        E::Binary { op, lhs, rhs } => match (op, &lhs.kind, &rhs.kind) {
            (B::And, ..) => {
                shown_there(lhs, out);
                shown_there(rhs, out);
            }
            (B::Eq | B::Gt | B::GtEq, E::Ident(id), _) if text(rhs) => out.push(id),
            (B::Eq | B::Lt | B::LtEq, _, E::Ident(id)) if text(lhs) => out.push(id),
            (B::NotEq, E::Ident(id), _) if nothing(rhs) => out.push(id),
            (B::NotEq, _, E::Ident(id)) if nothing(lhs) => out.push(id),
            _ => {}
        },
        _ => {}
    }
}

/// The value of `JSON.stringify(value, …)`, by its spelling.
fn json_value(e: &ast::Expr) -> Option<&ast::Expr> {
    let ast::ExprKind::Call { callee, args, .. } = &e.kind else {
        return None;
    };
    let ast::ExprKind::Member { object, prop, .. } = &callee.kind else {
        return None;
    };
    let json = matches!(&object.kind, ast::ExprKind::Ident(o) if o.name == "JSON");
    args.first().filter(|_| json && prop.name == "stringify")
}

/// The values the literal `e` holds that may be an `s[i]` (an index read or a name), by span.
fn shown_values(e: &ast::Expr, inside: bool, out: &mut Vec<Span>) {
    use ast::ExprKind as E;
    match &e.kind {
        E::Paren(x) => shown_values(x, inside, out),
        E::Array(xs) => xs.iter().for_each(|x| shown_values(x, true, out)),
        E::Object(props) => {
            for p in props {
                match p {
                    ast::ObjectProp::KeyValue(_, x) => shown_values(x, true, out),
                    ast::ObjectProp::Shorthand(id) => out.push(id.span),
                    _ => {}
                }
            }
        }
        E::Index { .. } | E::Ident(_) if inside => out.push(e.span),
        _ => {}
    }
}

/// What `e` reads by index, when that is a name or a path of names (`s` of `s[i]`, `this.src`).
pub(crate) fn indexed_path(e: &ast::Expr) -> Option<String> {
    use ast::ExprKind as E;
    fn path(e: &ast::Expr) -> Option<String> {
        match &e.kind {
            E::Ident(x) => Some(x.name.clone()),
            E::This => Some("this".into()),
            E::Paren(x) => path(x),
            E::Member {
                object,
                prop,
                optional: false,
            } => Some(format!("{}.{}", path(object)?, prop.name)),
            _ => None,
        }
    }
    match &e.kind {
        E::Paren(x) => indexed_path(x),
        E::Index {
            object,
            optional: false,
            ..
        } => path(object),
        _ => None,
    }
}
