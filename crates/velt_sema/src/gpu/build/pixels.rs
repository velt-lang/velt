//! A marked function that writes a texture in a loop over its pixels:
//!
//! ```text
//! for (let y = 0; y < out.size().y; y++) {
//!   for (let x = 0; x < out.size().x; x++) { … out.store(vec2i(x, y), color); }
//! }
//! ```
//!
//! The graphics card runs the inner loop's body once for each pixel, in no order: the two loop
//! variables become the function's last parameters. For an array of textures there is a third loop
//! around them, over the layers. As in a loop that is split by itself
//! ([`super::split`]) nobody may be able to tell in which order the turns ran, so a store takes just
//! the two variables as its place, by itself or in a function that is passed them ([`Spot`]).

use velt_common::{Diagnostic, Span};

use super::own::{Line, Texel};
use super::split::{for_parts, has_loop, is_local, For, Row, Split};
use super::{Builder, Reported, Runs, Target, R};
use crate::gpu::ir::{Buffer, Expr, Handle, Stmt, StmtKind, TextureOp, Ty, VarId};
use crate::hir::{self, Def, ExprKind as H, StmtKind as S};

/// The place of a pixel, by what it is made of.
#[derive(Clone, Copy, Debug)]
pub(super) enum Spot {
    /// `vec2i(x, y)`.
    Parts(Line, Line),
    /// A parameter.
    Var(VarId),
}

const FORM: &str = "write `for (let y = 0; y < out.size().y; y++) { for (let x = 0; x < out.size().x; x++) { … } }` for the pixels of `out`, with nothing but declarations between the two lines";

const LAYERS: &str = "write `for (let layer = 0; layer < out.layers(); layer++) { for (let y = 0; y < out.size().y; y++) { for (let x = 0; x < out.size().x; x++) { … } } }` for the pixels of `out`, with nothing but declarations between the lines";

/// The loops over pixels, in the order they are written.
struct Loops<'h> {
    layers: Option<For<'h>>,
    rows: For<'h>,
    columns: For<'h>,
}

impl Builder<'_, '_> {
    /// Does `def` take a texture it can write?
    pub(super) fn writes_texture(&self, def: &hir::FnDef) -> bool {
        self.takes(def, Handle::Writable2d) || self.writes_layers(def)
    }

    /// The same, one with layers?
    fn writes_layers(&self, def: &hir::FnDef) -> bool {
        self.takes(def, Handle::Writable2dArray)
    }

    fn takes(&self, def: &hir::FnDef, handle: Handle) -> bool {
        (def.params.iter()).any(|p| self.handle(p.ty) == Some(handle))
    }

    /// The loops of `def` over the rows and in it over the columns, and around both one over the layers
    /// where it writes a texture that has some.
    fn pixel_loops<'h>(&self, def: &'h hir::FnDef) -> Option<Loops<'h>> {
        let in_block = |b: &'h hir::Block| {
            let found = b.stmts.iter().find(|s| has_loop(s, &def.body.locals))?;
            for_parts(self.cx, found)
        };
        let first = in_block(&def.body.block)?;
        let (layers, rows) = match self.writes_layers(def) {
            true => {
                let rows = in_block(first.body)?;
                (Some(first), rows)
            }
            false => (None, first),
        };
        let columns = in_block(rows.body)?;
        Some(Loops {
            layers,
            rows,
            columns,
        })
    }

    /// The parameters for the column, the row and the layer of the run, named as the loops' variables.
    pub(super) fn pixel_params(&mut self, def: &hir::FnDef) -> Runs {
        let name = |f: &For| def.body.locals[f.local.0 as usize].name.clone();
        let names = self.pixel_loops(def).map(|l| {
            let layer = l.layers.as_ref().map(name);
            (name(&l.columns), name(&l.rows), layer)
        });
        let (x, y, layer) = names.unwrap_or(("x".into(), "y".into(), None));
        let layer = layer.or_else(|| self.writes_layers(def).then(|| "layer".into()));
        Runs {
            number: self.var(&x, Ty::U32, false, None),
            row: Some(self.var(&y, Ty::U32, false, None)),
            layer: layer.map(|l| self.var(&l, Ty::U32, false, None)),
            count: 0,
        }
    }

    /// The body of a function that is split so: what the run of a pixel does.
    pub(super) fn pixels_body(&mut self, def: &hir::FnDef, runs: Runs) -> R<Vec<Stmt>> {
        let (made, done) = self.apart(|s| Ok(s.pixels(def, runs)))?;
        done.map(|()| made)
    }

    fn pixels(&mut self, def: &hir::FnDef, runs: Runs) -> R<()> {
        let stmts = &def.body.block.stmts;
        let at = |stmts: &[hir::Stmt]| {
            let found = stmts.iter().position(|s| has_loop(s, &def.body.locals));
            found.ok_or(Reported)
        };
        let Some(loops) = self.pixel_loops(def) else {
            return Err(self.no_pixels(stmts[at(stmts)?].span));
        };
        let name = |f: &For| def.body.locals[f.local.0 as usize].name.clone();
        // The column's variable isn't there yet.
        self.f.split = Some(Split {
            run: runs.number,
            local: loops.columns.local,
            var: runs.number,
            wide: false,
            outside: self.f.vars.len(),
            name: name(&loops.columns),
            count: 0,
            row: None,
            layer: None,
        });
        let (mut done, mut stmts) = (Ok(()), &stmts[..]);
        let mut behind: Vec<&hir::Stmt> = vec![];
        let mut texture = None;
        // From the outermost: what stands before it, its variable, and what it counts up to.
        let of = [
            (loops.layers.as_ref(), runs.layer, None),
            (Some(&loops.rows), runs.row, Some(1)),
            (Some(&loops.columns), Some(runs.number), Some(0)),
        ];
        for (f, run, part) in of {
            let (Some(f), Some(run)) = (f, run) else {
                continue;
            };
            let k = at(stmts)?;
            done = done.and(self.around(def, &stmts[..k]));
            behind.extend(&stmts[k + 1..]);
            let (var, wide) = self.counter(f, run, stmts[k].span)?;
            let outside = self.f.vars.len();
            if let Some(s) = &mut self.f.split {
                let row = Row {
                    run,
                    local: f.local,
                    var,
                    wide,
                    name: name(f),
                };
                match part {
                    None => s.layer = Some(row),
                    Some(1) => s.row = Some(row),
                    _ => (s.var, s.wide, s.outside) = (var, wide, outside),
                }
            }
            let below = self.pixels_below(f, part)?;
            if texture.replace(below).is_some_and(|t| t != below) {
                return Err(self.no_pixels(f.cond.span));
            }
            stmts = &f.body.stmts;
        }
        let before = self.f.targets.len();
        for f in (loops.layers.iter()).chain([&loops.rows, &loops.columns]) {
            self.f.targets.push(Target {
                label: f.label.cloned(),
                is_loop: true,
                broken: false,
                split: false,
            });
        }
        if let Some(t) = self.f.targets.last_mut() {
            t.split = true;
        }
        if let (Some(s), Some(t)) = (&mut self.f.split, texture) {
            s.count = t.param;
        }
        let body = self.block(loops.columns.body);
        self.f.targets.truncate(before);
        self.f.out.extend(body?);
        for s in behind {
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

    /// The texture whose width (`part` 0), height (1) or number of layers (`None`) `f` counts up to:
    /// `x < out.size().x`, or a `const` made of it.
    fn pixels_below(&mut self, f: &For<'_>, part: Option<u8>) -> R<Buffer> {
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
                    if xs.is_empty() && parts.is_some() && parts == part =>
                {
                    return Ok(b)
                }
                Expr::Texture(TextureOp::Layers, b, ..)
                    if part.is_none()
                        && self.program.handles.get(&b) == Some(&Handle::Writable2dArray) =>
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
        let marked = self.frames.first().map(|f| f.def);
        let layered = marked.is_some_and(|d| match &self.cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => self.writes_layers(f),
            _ => false,
        });
        let (does, form) = match layered {
            true => (
                "takes a `WritableTexture2DArray` and has loops that aren't over its layers and pixels",
                LAYERS,
            ),
            false => (
                "takes a `WritableTexture2D` and has a loop that isn't over its pixels",
                FORM,
            ),
        };
        self.refuse_with(does, span, |d| {
            d.with_note(form)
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

    /// The error for the store `t` in another place than the pixel of the run, whose column, row and
    /// layer are called `x`, `y` and `layer`.
    pub(super) fn not_its_pixel(
        &mut self,
        t: &Texel,
        (x, y, layer): (&str, Option<&str>, Option<&str>),
    ) {
        let name = self.bound_name(t.texture);
        let msg = format!("this writes `{name}` at another place than the pixel of its turn, so the loop can't be split into runs for the graphics card");
        let note = match (y, layer, t.layer) {
            (Some(_), Some(layer), None) => format!("`{name}` has no layers, and the turns of `{layer}` would all write the same pixels: write it in a function of its own"),
            (Some(_), None, Some(_)) => LAYERS.into(),
            (Some(y), Some(layer), _) => format!("two turns may write one pixel, and there the turns run at once: the place is `vec2i({x}, {y})` and the layer `{layer}`, of the three loops' variables, or these `as i32`"),
            (Some(y), None, None) => format!("two turns may write one pixel, and there the turns run at once: the place is `vec2i({x}, {y})`, of the two loops' variables, or `vec2i({x} as i32, {y} as i32)`"),
            (None, ..) => FORM.into(),
        };
        self.tell_access(Diagnostic::error(msg, t.span).with_note(note));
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
