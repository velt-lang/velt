//! A marked function that writes a texture in a loop over its pixels:
//!
//! ```text
//! for (let y = 0; y < out.size().y; y++) {
//!   for (let x = 0; x < out.size().x; x++) { … out.store(vec2i(x, y), color); }
//! }
//! ```
//!
//! The graphics card runs the inner loop's body once for each pixel, in no order: the two loop
//! variables become the function's last parameters. As in a loop that is split by itself
//! ([`super::split`]) nobody may be able to tell in which order the turns ran, so a store takes just
//! the two variables as its place, by itself or in a function that is passed them ([`Spot`]).

use velt_common::{Diagnostic, Span};

use super::own::Line;
use super::split::{for_parts, has_loop, is_local, For, Row, Split};
use super::{Builder, Reported, Target, R};
use crate::gpu::ir::{Buffer, Expr, Handle, Stmt, StmtKind, TextureOp, Ty, VarId};
use crate::hir::{self, ExprKind as H, StmtKind as S};

/// The place of a pixel, by what it is made of.
#[derive(Clone, Copy, Debug)]
pub(super) enum Spot {
    /// `vec2i(x, y)`.
    Parts(Line, Line),
    /// A parameter.
    Var(VarId),
}

const FORM: &str = "write `for (let y = 0; y < out.size().y; y++) { for (let x = 0; x < out.size().x; x++) { … } }` for the pixels of `out`, with nothing but declarations between the two lines";

impl Builder<'_, '_> {
    /// Does `def` take a texture it can write?
    pub(super) fn writes_texture(&self, def: &hir::FnDef) -> bool {
        (def.params.iter()).any(|p| self.handle(p.ty) == Some(Handle::Writable2d))
    }

    /// The loop over the rows of `def` and the one over the columns in it.
    fn pixel_loops<'h>(&self, def: &'h hir::FnDef) -> Option<(For<'h>, For<'h>)> {
        let is_loop = |s: &&hir::Stmt| has_loop(s, &def.body.locals);
        let rows = for_parts(self.cx, def.body.block.stmts.iter().find(is_loop)?)?;
        let columns = for_parts(self.cx, rows.body.stmts.iter().find(is_loop)?)?;
        Some((rows, columns))
    }

    /// The parameters for the column and the row of the run, named as the loops' variables.
    pub(super) fn pixel_params(&mut self, def: &hir::FnDef) -> (VarId, VarId) {
        let names = self.pixel_loops(def).map(|(rows, columns)| {
            [columns, rows].map(|f| def.body.locals[f.local.0 as usize].name.clone())
        });
        let [x, y] = names.unwrap_or(["x".into(), "y".into()]);
        let x = self.var(&x, Ty::U32, false, None);
        (x, self.var(&y, Ty::U32, false, None))
    }

    /// The body of a function that is split so: what the run of a pixel does.
    pub(super) fn pixels_body(&mut self, def: &hir::FnDef, x: VarId, y: VarId) -> R<Vec<Stmt>> {
        let (made, done) = self.apart(|s| Ok(s.pixels(def, x, y)))?;
        done.map(|()| made)
    }

    fn pixels(&mut self, def: &hir::FnDef, x: VarId, y: VarId) -> R<()> {
        let stmts = &def.body.block.stmts;
        let at = stmts.iter().position(|s| has_loop(s, &def.body.locals));
        let at = at.ok_or(Reported)?;
        let Some((rows, columns)) = self.pixel_loops(def) else {
            return Err(self.no_pixels(stmts[at].span));
        };
        let mut done = self.around(def, &stmts[..at]);
        let (var, wide) = self.counter(&rows, y, stmts[at].span)?;
        let name = |f: &For| def.body.locals[f.local.0 as usize].name.clone();
        let row = Row {
            run: y,
            local: rows.local,
            var,
            wide,
            name: name(&rows),
        };
        // The column's variable isn't there yet.
        self.f.split = Some(Split {
            run: x,
            local: columns.local,
            var: x,
            wide: false,
            outside: self.f.vars.len(),
            name: name(&columns),
            count: 0,
            row: Some(row),
        });
        let texture = self.pixels_below(&rows, 1)?;
        let inner = rows.body.stmts.iter();
        let k = inner.clone().position(|s| has_loop(s, &def.body.locals));
        let k = k.ok_or(Reported)?;
        done = done.and(self.around(def, &rows.body.stmts[..k]));
        let (var, wide) = self.counter(&columns, x, rows.body.stmts[k].span)?;
        if let Some(s) = &mut self.f.split {
            (s.var, s.wide, s.outside) = (var, wide, self.f.vars.len());
            s.count = texture.param;
        }
        if self.pixels_below(&columns, 0)? != texture {
            return Err(self.no_pixels(columns.cond.span));
        }
        for (f, split) in [(&rows, false), (&columns, true)] {
            self.f.targets.push(Target {
                label: f.label.cloned(),
                is_loop: true,
                broken: false,
                split,
            });
        }
        let body = self.block(columns.body);
        self.f.targets.truncate(self.f.targets.len() - 2);
        self.f.out.extend(body?);
        for s in rows.body.stmts[k + 1..].iter().chain(&stmts[at + 1..]) {
            done = done.and(self.after_loop(s));
        }
        done
    }

    /// What stands before a loop: declarations, which each run works out for itself.
    fn around(&mut self, def: &hir::FnDef, stmts: &[hir::Stmt]) -> R<()> {
        debug_assert!(!stmts.iter().any(|s| has_loop(s, &def.body.locals)));
        let mut done = Ok(());
        for s in stmts {
            done = done.and(self.before_loop(s));
        }
        done
    }

    /// Declares the variable of `f`: the number `run`, or an `i32` made of it.
    fn counter(&mut self, f: &For<'_>, run: VarId, span: Span) -> R<(VarId, bool)> {
        let mut found = None;
        for l in f.lets {
            match &l.kind {
                S::Let {
                    local,
                    init: Some(init),
                } if *local == f.local => found = Some(self.run_variable(*local, init, run)?),
                S::Let { .. } | S::LetPat { .. } => self.stmt(l)?,
                _ => return Err(self.no_pixels(l.span)),
            }
        }
        found.ok_or(()).map_err(|()| self.no_pixels(span))
    }

    /// The texture whose width (`part` 0) or height `f` counts up to: `x < out.size().x`, or a
    /// `const` made of it.
    fn pixels_below(&mut self, f: &For<'_>, part: u8) -> R<Buffer> {
        let H::Binary {
            op: hir::BinOp::Lt,
            lhs,
            rhs,
        } = &f.cond.kind
        else {
            return Err(self.no_pixels(f.cond.span));
        };
        if !is_local(self.cx, lhs, f.local) {
            return Err(self.no_pixels(f.cond.span));
        }
        let limit = match (self.plain_ty(rhs.ty), self.value(rhs)) {
            (_, Some(_)) => return Err(self.no_pixels(f.cond.span)),
            (Some(_), None) => self.expr(rhs)?,
            (None, None) => self.whole(rhs)?,
        };
        let mut e = limit.e;
        let mut parts = None;
        loop {
            e = match e {
                Expr::Convert(_, x) => *x,
                Expr::Part(x, first, 1) if parts.is_none() => {
                    parts = Some(first);
                    *x
                }
                // Only a texture that is written has a size without a level.
                Expr::Texture(TextureOp::Size, b, _, xs)
                    if xs.is_empty() && parts == Some(part) =>
                {
                    return Ok(b)
                }
                Expr::Var(v) => match self.init_of(v) {
                    Some(e) => e,
                    None => return Err(self.no_pixels(f.cond.span)),
                },
                _ => return Err(self.no_pixels(f.cond.span)),
            }
        }
    }

    /// What the constant `v` was declared with, before the loop.
    fn init_of(&self, v: VarId) -> Option<Expr> {
        let init = self.f.out.iter().find_map(|s| match &s.kind {
            StmtKind::Let(x, Some(e)) if *x == v => Some(e.clone()),
            _ => None,
        });
        init.filter(|_| !self.f.vars[v.0].mutable)
    }

    fn no_pixels(&mut self, span: Span) -> Reported {
        let does = "takes a `WritableTexture2D` and has a loop that isn't over its pixels";
        self.refuse_with(does, span, |d| {
            d.with_note(FORM)
                .with_note("the graphics card runs the body once for each pixel")
        })
    }

    /// The place `e`, an `Ints(2)`, when it can be told what it is.
    pub(super) fn spot(&self, e: &Expr) -> Option<Spot> {
        match e {
            Expr::Ints(2, xs) => match &xs[..] {
                [x, y] => Some(Spot::Parts(self.line(x)?, self.line(y)?)),
                _ => None,
            },
            Expr::Var(v) if !self.f.vars[v.0].mutable => {
                Some(self.f.spots.get(v).copied().unwrap_or(Spot::Var(*v)))
            }
            _ => None,
        }
    }

    /// The error for the store at `span` in another place than the pixel of the run, whose row and
    /// column are called `y` and `x`.
    pub(super) fn not_its_pixel(&mut self, texture: Buffer, span: Span, x: &str, y: Option<&str>) {
        let name = self.bound_name(texture);
        let msg = format!("this writes `{name}` at another place than the pixel of its turn, so the loop can't be split into runs for the graphics card");
        let note = match y {
            Some(y) => format!("two turns may write one pixel, and there the turns run at once: the place is `vec2i({x}, {y})`, of the two loops' variables, or `vec2i({x} as i32, {y} as i32)`"),
            None => FORM.into(),
        };
        self.tell_access(Diagnostic::error(msg, span).with_note(note));
    }

    /// The error for an array that is written in a loop over pixels, but by more than adding.
    pub(super) fn not_a_texture(&mut self, array: Buffer, span: Span) {
        let name = self.bound_name(array);
        let msg = format!("this writes `{name}`, an array, in a loop over the pixels of a texture: this can't run on the graphics card");
        self.tell_access(Diagnostic::error(msg, span).with_note("which element is a pixel's own can't be told: turns can add to whole numbers at once, `counts[k] += 1` for any `k`, when the loop does nothing else with the array; write any other in a function of its own, with a loop over it"));
    }

    fn bound_name(&self, b: Buffer) -> String {
        let root = self.cx.fn_info(b.root);
        let param = root.params.get(b.param as usize);
        param.map_or(String::new(), |p| p.name.clone())
    }
}
