//! Which elements of the buffers a marked function reads and writes are its run's own: `xs[i]` for
//! the number `i` of the run, or `xs[i * N + c]` with whole numbers `c < N`, by the function itself
//! and those it calls. Such an array needs `N` elements for each run (`GpuParam.perRun`). In a
//! function that is split at its loop ([`super::split`]) every write has to be to one, and every
//! read of an array that is written: a turn of the loop would see what an earlier one wrote.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};

use super::pixels::Spot;
use super::shared::{self, Does};
use super::taken::{Change, Take};
use super::{Builder, Frame, Reported, R};
use crate::gpu::ir::{Array, BinOp, Buffer, Expr, FuncId, Lit, Ty, VarId};

/// `var * by` and at most `plus` more, which no `u32` cuts off while the element lies in an array: the library
/// compares `by` times the number of runs with its length.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Line {
    pub var: VarId,
    pub by: u32,
    pub plus: u32,
}

impl Line {
    pub(super) fn of(var: VarId) -> Self {
        Line {
            var,
            by: 1,
            plus: 0,
        }
    }

    /// This line, of a variable that is `x` itself.
    fn at(self, x: Step) -> Option<Step> {
        Some(Step {
            of: x.of,
            by: x.by.checked_mul(self.by)?,
            plus: (x.plus.checked_mul(self.by)?).checked_add(self.plus)?,
        })
    }
}

/// [`Line`] of the number of the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Step {
    of: Run,
    by: u32,
    plus: u32,
}

/// What of the run a variable is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Run {
    /// Its number; in a loop over pixels ([`super::pixels`]) the column of its pixel.
    Number,
    Row,
    /// The layer of its pixel in an array of textures.
    Layer,
    /// The place of its pixel, column and row together.
    Pixel,
    /// What `atomicAdd` gave it from this element of this parameter.
    Taken(u32, u32),
}

/// The run's own elements of an array: so many for each number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Own {
    of: Run,
    by: u32,
}

impl Own {
    fn is_taken(self) -> bool {
        matches!(self.of, Run::Taken(..))
    }
}

impl Run {
    fn itself(self) -> Step {
        Step {
            of: self,
            by: 1,
            plus: 0,
        }
    }
}

/// An element that is read or written.
#[derive(Clone, Debug)]
pub(super) struct Access {
    pub buffer: Buffer,
    pub at: Option<Line>,
    /// The element, where it is the same in every run.
    pub elem: Option<u32>,
    grid: Option<Grid>,
    pub does: Does,
    pub span: Span,
}

impl Access {
    fn writes(&self) -> bool {
        self.does != Does::Read
    }
}

/// `row * width + column`, of variables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Grid {
    product: [VarId; 2],
    column: VarId,
}

/// What one function of the program touches, in the order of `ir::Program::funcs`.
#[derive(Clone, Debug, Default)]
pub(super) struct Touched {
    pub accesses: Vec<Access>,
    /// The variables that hold what `atomicAdd` gave.
    pub takes: FxHashMap<VarId, Take>,
    /// The functions it calls: with what, and where.
    pub calls: Vec<(FuncId, Vec<Option<Passed>>, Span)>,
    /// The textures it writes, and where.
    pub(super) texels: Vec<Texel>,
}

/// A pixel that is written.
#[derive(Clone, Debug)]
pub(super) struct Texel {
    pub texture: Buffer,
    pub at: Option<Spot>,
    /// The layer, of an array of textures, and what is known of it.
    pub layer: Option<Option<Line>>,
    pub span: Span,
}

/// What is known of an argument.
#[derive(Clone, Copy, Debug)]
pub(super) enum Passed {
    Line(Line),
    Spot(Spot),
}

/// More ways to call the functions than this are taken for ones with any number: each of a chain
/// of functions could call the next with `i * 2` and `i * 2 + 1`.
const MOST_WAYS: usize = 4096;

/// A walk from the marked function.
#[derive(Default)]
struct Walk {
    seen: FxHashSet<(FuncId, Vec<Option<Step>>)>,
    /// What is done with the numbers that places are taken from.
    changes: Vec<Change>,
    /// The elements each buffer has for a run, by its parameter.
    own: FxHashMap<u32, u32>,
    /// The buffers that are written, with a run's own elements by the first write and its place.
    written: FxHashMap<u32, Option<(Own, Span)>>,
    uses: shared::AllUses,
    /// The buffers whose elements are atomic there: nobody's own.
    shared: Vec<u32>,
    /// The name of the loop variable: tell what isn't the run's own.
    tell: Option<String>,
    /// That of the rows in a loop over pixels.
    row: Option<String>,
    /// That of the layers in one over an array of textures.
    layer: Option<String>,
    bad: bool,
}

impl Builder<'_, '_> {
    /// `e` as a line of a variable; one that is assigned again may not stay so.
    pub(super) fn line(&self, e: &Expr) -> Option<Line> {
        match e {
            Expr::Var(v) if !self.f.vars[v.0].mutable => Some(self.f.lines[v.0]),
            Expr::Convert(ty, x) if ty.is_int() && self.expr_ty(x).is_int() => self.line(x),
            Expr::Binary(op, a, b) if self.expr_ty(a).is_int() => {
                if *op == BinOp::Add {
                    // `i * 3 + k`, where `k` is below 3.
                    let (l, n) = match (self.line(a), self.most(b)) {
                        (Some(l), Some(n)) => (l, n),
                        _ => (self.line(b)?, self.most(a)?),
                    };
                    let plus = l.plus.checked_add(n)?;
                    return Some(Line { plus, ..l });
                }
                let (l, n) = match (self.line(a), self.whole_const(b)) {
                    (Some(l), Some(n)) => (l, n),
                    _ if *op == BinOp::Shl => return None,
                    _ => (self.line(b)?, self.whole_const(a)?),
                };
                let times = |n: u32| {
                    let (by, plus) = (l.by.checked_mul(n)?, l.plus.checked_mul(n)?);
                    Some(Line { by, plus, ..l }).filter(|l| l.by > 0)
                };
                match op {
                    BinOp::Mul => times(n),
                    BinOp::Shl => times(1u32.checked_shl(n)?),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The whole number from 0 that `e` is in every run.
    pub(super) fn whole_const(&self, e: &Expr) -> Option<u32> {
        let known = match e {
            Expr::Lit(l) => Some(*l),
            Expr::Const(c) => {
                let c = &self.program.consts[c.0];
                c.values.first().copied().filter(|_| !c.table)
            }
            Expr::Var(v) => self.f.known[v.0],
            _ => None,
        };
        match known? {
            Lit::U32(n) => Some(n),
            Lit::I32(n) => n.try_into().ok(),
            _ => None,
        }
    }

    /// Declares that variable `v`, never assigned again, is `e`.
    pub(super) fn is_line(&mut self, v: VarId, e: &Expr) {
        if let Some(line) = self.line(e) {
            self.f.lines[v.0] = line;
        }
        self.f.most[v.0] = self.most(e);
        if let Some(grid) = self.grid(e) {
            self.f.grids.insert(v, grid);
        }
        if let (Ty::Ints(_), Some(spot)) = (self.expr_ty(e), self.spot(e)) {
            self.f.spots.insert(v, spot);
        }
    }

    fn grid(&self, e: &Expr) -> Option<Grid> {
        let var = |e: &Expr| match e {
            Expr::Var(v) => Some(*v),
            _ => None,
        };
        let (a, b) = match e {
            Expr::Var(v) => return self.f.grids.get(v).copied(),
            Expr::Convert(_, x) => return self.grid(x),
            Expr::Binary(BinOp::Add, a, b) => (a, b),
            _ => return None,
        };
        let (x, y, c) = match (&**a, &**b) {
            (Expr::Binary(BinOp::Mul, x, y), c) | (c, Expr::Binary(BinOp::Mul, x, y)) => (x, y, c),
            _ => return None,
        };
        Some(Grid {
            product: [var(x)?, var(y)?],
            column: var(c)?,
        })
    }

    /// Notes that the element of `array` at `index` is read or written.
    pub(super) fn touch(&mut self, array: Array, index: &Expr, does: Does, span: Span) {
        if let Array::Buffer(buffer) = array {
            let at = self.line(index);
            let grid = self.grid(index);
            let elem = self.whole_const(index);
            self.f.touched.accesses.push(Access {
                buffer,
                at,
                elem,
                grid,
                does,
                span,
            });
        }
    }

    pub(super) fn touch_call(&mut self, f: FuncId, args: &[Expr], span: Span) {
        let passed = |a: &Expr| match self.expr_ty(a) {
            Ty::Ints(_) => self.spot(a).map(Passed::Spot),
            _ => self.line(a).map(Passed::Line),
        };
        let args = args.iter().map(passed).collect();
        self.f.touched.calls.push((f, args, span));
    }

    /// The elements for each run in the buffers the marked function `func` uses so, by their
    /// parameter; with the name of its loop variable, an error for each element that isn't the run's
    /// own and is written, or may be.
    pub(super) fn own(
        &mut self,
        root: Frame,
        func: FuncId,
        (run, row, layer): (VarId, Option<VarId>, Option<VarId>),
        name: Option<String>,
    ) -> R<FxHashMap<u32, u32>> {
        let f = &self.program.funcs[func.0];
        let step = |k: usize| match k {
            k if k == run.0 => Some(Run::Number.itself()),
            k if row.is_some_and(|r| r.0 == k) => Some(Run::Row.itself()),
            k if layer.is_some_and(|l| l.0 == k) => Some(Run::Layer.itself()),
            _ => None,
        };
        let args: Vec<Option<Step>> = (0..f.params).map(step).collect();
        let mut w = Walk {
            row: row.map(|r| f.vars[r.0].name.clone()),
            layer: layer.map(|l| f.vars[l.0].name.clone()),
            changes: self.changes(func),
            ..Walk::default()
        };
        let def = root.def;
        self.frames.push(root);
        self.walk(func, args.clone(), &mut w);
        w.shared = self.share(def, &w.uses);
        w.own.retain(|param, _| !w.shared.contains(param));
        w.bad = self.takes_beside(def, &w.uses, &w.shared);
        if name.is_some() && !w.bad {
            w.tell = name;
            w.seen.clear();
            self.walk(func, args, &mut w);
        }
        self.frames.pop();
        match w.bad {
            true => Err(Reported),
            // The elements of an array have nothing to do with the pixels.
            false if row.is_some() => Ok(FxHashMap::default()),
            false => Ok(w.own),
        }
    }

    /// `args`: what the parameters of `func` are of the number of the run.
    fn walk(&mut self, func: FuncId, args: Vec<Option<Step>>, w: &mut Walk) {
        let args = match w.seen.len() < MOST_WAYS {
            true => args,
            false => vec![None; args.len()],
        };
        if !w.seen.insert((func, args.clone())) {
            return;
        }
        let touched = self.touched[func.0].clone();
        let changes = w.changes.clone();
        let step = |at: Option<Line>| {
            let l = at?;
            match args.get(l.var.0) {
                Some(of) => l.at((*of)?),
                None => {
                    let (param, elem) = touched.takes.get(&l.var)?.own(&changes).ok()?;
                    l.at(Run::Taken(param, elem).itself())
                }
            }
        };
        for a in &touched.accesses {
            let param = a.buffer.param;
            let own = step(a.at).and_then(|s| match s.of {
                Run::Taken(..) => (s.by == 1 && s.plus == 0).then_some(Own { of: s.of, by: 1 }),
                // No element of an array is a pixel's own, but all may add to one.
                _ if w.row.is_some() => None,
                of => (s.plus < s.by).then_some(Own { of, by: s.by }),
            });
            if w.shared.contains(&param) {
                continue;
            }
            shared::note(&mut w.uses, a, own);
            if let (true, None) = (w.row.is_some() && a.writes(), own) {
                if w.tell.is_some() {
                    self.not_a_texture(a.buffer, a.span);
                    w.bad = true;
                }
                continue;
            }
            if let Some(own) = own.filter(|o| !o.is_taken()) {
                let most = w.own.entry(param).or_insert(own.by);
                *most = own.by.max(*most);
            }
            if a.writes() {
                let first = w.written.entry(param).or_insert(None);
                *first = first.or(own.map(|own| (own, a.span)));
            }
            let (Some(name), Some(first)) = (&w.tell, w.written.get(&param)) else {
                continue;
            };
            match (own, first) {
                (Some(own), Some((first, _))) if own == *first => continue,
                // Only written at other places, which is told there.
                (Some(_), None) => continue,
                (Some(own), Some((first, at))) if own.of == first.of => {
                    self.two_steps(a, name, own.by, (first.by, *at));
                }
                (Some(_), Some((_, at))) => self.two_numbers(a, *at),
                _ => self.not_own(a, name, func, w),
            }
            w.bad = true;
        }
        let spot = |spot: Spot| match spot {
            Spot::Var(v) => (*args.get(v.0)?).filter(|s| s.of == Run::Pixel),
            Spot::Parts(x, y) => {
                let is = |l, of: Run| step(Some(l)) == Some(of.itself());
                (is(x, Run::Number) && is(y, Run::Row)).then(|| Run::Pixel.itself())
            }
        };
        if let Some(name) = &w.tell {
            for t in &touched.texels {
                // In a loop over layers each turn has a layer, so a texture without is written twice.
                let layer = match t.layer {
                    Some(l) => step(l) == Some(Run::Layer.itself()),
                    None => w.layer.is_none(),
                };
                if t.at.and_then(spot).is_none() || !layer {
                    let names = (name.as_str(), w.row.as_deref(), w.layer.as_deref());
                    self.not_its_pixel(t, names);
                    w.bad = true;
                }
            }
        }
        for (f, passed, span) in &touched.calls {
            self.frames.push(Frame {
                def: self.frames[0].def,
                name: self.program.funcs[f.0].name.clone(),
                call: *span,
                told_at_call: false,
            });
            let passed = passed.iter().map(|a| match a {
                Some(Passed::Line(l)) => step(Some(*l)),
                Some(Passed::Spot(s)) => spot(*s),
                None => None,
            });
            self.walk(*f, passed.collect(), w);
            self.frames.pop();
        }
    }

    /// The name of the array `a` is an element of, and what is done with it.
    pub(super) fn touches(&self, a: &Access) -> (String, &'static str) {
        let root = self.cx.fn_info(a.buffer.root);
        let array = root.params.get(a.buffer.param as usize);
        let does = if a.writes() { "writes" } else { "reads" };
        (array.map_or(String::new(), |p| p.name.clone()), does)
    }

    fn not_own(&mut self, a: &Access, run: &str, func: FuncId, w: &Walk) {
        let (array, does) = self.touches(a);
        let sum = match self.whole_buffer(a.buffer) {
            true => format!("; a sum or a count is `{array}[k] += …`, for any `k`"),
            false => String::new(),
        };
        let rows = self.rows(a, run, func);
        let (which, note) = match a.writes() {
            true if rows.is_some() => ("", rows.unwrap_or_default()),
            true => (
                "",
                format!("its turns run there at once: each writes only its own element, `{array}[{run}]`, or `{array}[{run} * 4 + c]` with `c` from 0 to 3: a number, a constant or an inner loop's `c < 4`; a helper takes the whole place, `put({array}, {run} * 4 + c)`{sum}; for anything else number the runs yourself, with a parameter `@index {run}: u32`"),
            ),
            false => (
                ", which the loop writes,",
                "on the processor it sees what an earlier turn wrote, and there the turns run at once: write to another array than the one that is read".into(),
            ),
        };
        let takes = &self.touched[func.0].takes;
        let take = takes.get(&a.at.map_or(VarId(usize::MAX), |l| l.var));
        let msg = format!("this {does} `{array}`{which} at another place than `{run}`, so the loop can't be split into runs for the graphics card");
        let called = self.touched[func.0].calls.iter();
        let called = called.map(|c| &self.touched[c.0 .0].takes);
        let (take, takes) = (take.cloned(), called.chain([takes]).any(|t| !t.is_empty()));
        let d = Diagnostic::error(msg, a.span);
        if let Some(d) = take.map(|t| self.why_not_taken(d.clone(), &t, &w.changes)) {
            return self.tell_access(d);
        }
        let d = self.why_not_shared(d, a, &array, w.uses.get(&a.buffer.param));
        self.tell_access(d.unwrap_or_else(|d| match takes && a.writes() {
            true => d.with_note("a place from `atomicAdd` is held in a `const` of the function that calls it, and used as it is"),
            false => d.with_note(note),
        }));
    }

    /// How the loops over rows and columns around the write `a` are one.
    fn rows(&self, a: &Access, run: &str, func: FuncId) -> Option<String> {
        let (f, grid) = (&self.program.funcs[func.0], a.grid?);
        let [x, y] = grid.product;
        // The width comes from outside: a parameter, which the run is, too.
        let given = |v: VarId| v.0 < f.params && f.vars[v.0].name != run;
        let (row, width) = match (given(x), given(y)) {
            (false, true) => (x, y),
            (true, false) => (y, x),
            _ => return None,
        };
        let name = |v: VarId| &f.vars[v.0].name;
        let (row, width, column) = (name(row), name(width), name(grid.column));
        if row != run && column != run {
            return None;
        }
        let (array, _) = self.touches(a);
        Some(format!("the runs are the turns of one loop: for rows and columns write `for (let i: u32 = 0; i < {array}.length; i++)` with `const {row} = i / {width}` and `const {column} = i % {width}`, and `{array}[i] = …`"))
    }

    fn two_steps(&mut self, a: &Access, run: &str, by: u32, first: (u32, Span)) {
        let (array, does) = self.touches(a);
        let each = |by: u32| match by {
            1 => "1 element".to_string(),
            by => format!("{by} elements"),
        };
        let msg = format!("this {does} `{array}` as if each `{run}` had {} of it, and another line writes it as if it had {}, so the loop can't be split into runs for the graphics card", each(by), each(first.0));
        let mut d = Diagnostic::error(msg, a.span);
        // One line of a function that is called with both.
        if first.1 != a.span {
            d = d.with_label(first.1, "written here");
        }
        let d =
            d.with_note("one turn would use what is another's, and there the turns run at once");
        self.tell_access(d);
    }

    /// A run's own by its number, and by one it took: they may be the same.
    fn two_numbers(&mut self, a: &Access, first: Span) {
        let (array, does) = self.touches(a);
        let msg = format!("this {does} `{array}` at a place that another turn may have taken, so the loop can't be split into runs for the graphics card");
        let d = Diagnostic::error(msg, a.span)
            .with_label(first, "written here")
            .with_note(format!("where `{array}` is written at a place from `atomicAdd`, it is used at places from the same number only: write the rest to another array"));
        self.tell_access(d);
    }

    pub(super) fn tell_access(&mut self, mut d: Diagnostic) {
        if let [_, first, ..] = &self.frames[..] {
            d = d.with_label(first.call, "in this call");
        }
        self.tell(d);
    }

    /// `i * 4 + k` and the like as an index, with `number`s that count a loop's turns, as a `u32`. It
    /// is the same element of an array: a number the `u32` cuts off is outside every array.
    pub(super) fn wide_index(&mut self, e: &crate::hir::Expr) -> Option<super::Val> {
        if !self.uses_wide_run(e) {
            return None;
        }
        Some(super::Val {
            e: self.wide_line(e)?,
            ty: Ty::U32,
            known: None,
        })
    }

    fn wide_line(&mut self, e: &crate::hir::Expr) -> Option<Expr> {
        use crate::hir::{BinOp as Op, ExprKind as H};
        let e = super::split::bare(self.cx, e);
        let (op, lhs, rhs) = match &e.kind {
            H::Local(l, _) if self.wide_var(*l).is_some() => {
                return self.wide_var(*l).map(Expr::Var)
            }
            // A `k: u32`, or an `i32`, below 0 a number that is as much too large.
            _ if self.plain_ty(e.ty).is_some_and(Ty::is_int) && super::loops::calculates(e) => {
                let v = self.expr(e).ok()?;
                return self.convert(Ty::U32, v, e.span).ok().map(|v| v.e);
            }
            H::Binary { op, lhs, rhs } => (op, lhs, rhs),
            _ => return None,
        };
        let op = match op {
            Op::Add => BinOp::Add,
            Op::Mul => BinOp::Mul,
            _ => return None,
        };
        let number = |s: &mut Self, e: &crate::hir::Expr| {
            let n = s.value(e)?.whole()?;
            let n = u32::try_from(n).ok().filter(|n| *n < 1 << 31)?;
            Some(Expr::Lit(Lit::U32(n)))
        };
        let (a, b) = match self.wide_line(lhs) {
            Some(a) => (a, number(self, rhs).or_else(|| self.wide_line(rhs))?),
            None => (number(self, lhs)?, self.wide_line(rhs)?),
        };
        Some(Expr::Binary(op, Box::new(a), Box::new(b)))
    }
}
