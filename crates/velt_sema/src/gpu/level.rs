//! Where a texture may be read without a level (`Texture2D.sample`). The graphics card runs four
//! neighbouring pixels together and takes the level from how far the place moves between them, so all
//! four have to come to the line: it may stand under a condition only when that is the same for every
//! pixel. The languages' own validators ask for it, naming a line of the printed text.
//!
//! What is the same for every pixel: constants, and the structs, numbers and `bool`s a marked function
//! takes, when the library passes them from the uniform block or a pipeline constant
//! (`GpuParam.uniform` says which have to be). A vector is a place, a colour or a direction, which come
//! from the vertices. A value is followed through variables, helpers and their results; whatever is
//! read from a buffer or a texture may differ.

use velt_common::Span;

use super::ir::{Expr, Func, FuncId, Item, Loop, Place, Program, Stmt, StmtKind, TextureOp, VarId};
use super::names;

/// What a value or a way through the code depends on: parameters of the function, or something that
/// may differ from pixel to pixel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Depends {
    params: Vec<usize>,
    differs: bool,
}

impl Depends {
    fn differs() -> Self {
        Depends {
            params: vec![],
            differs: true,
        }
    }

    /// Adds what `other` depends on; true when that is something new.
    fn add(&mut self, other: &Depends) -> bool {
        let before = (self.params.len(), self.differs);
        for p in &other.params {
            if !self.params.contains(p) {
                self.params.push(*p);
            }
        }
        self.differs |= other.differs;
        before != (self.params.len(), self.differs)
    }

    fn with(mut self, other: &Depends) -> Self {
        self.add(other);
        self
    }
}

/// A line that reads a texture so, or a call of a function that does.
#[derive(Clone, Debug, Default)]
pub(crate) struct Read {
    /// The calls that lead to it, and last the line itself.
    pub way: Vec<Span>,
    under: Depends,
}

/// What is known of a function once it is looked at.
#[derive(Clone, Debug, Default)]
struct Known {
    reads: Vec<Read>,
    /// What its result depends on.
    result: Depends,
}

/// What a marked function that reads a texture without a level asks for.
#[derive(Clone, Debug, Default)]
pub(crate) struct PixelOnly {
    /// Its first such line, whatever the way to it is.
    pub first: Read,
    /// The parameters a condition around one is made of: they have to be the same for
    /// every pixel.
    pub uniform: Vec<VarId>,
    /// A line that not every pixel comes to.
    pub wrong: Option<Read>,
}

/// `None` for a marked function `root` that always says the level. `may_be_same` tells which of
/// its parameters a library can pass the same for every pixel.
pub(crate) fn pixel_only(
    program: &Program,
    root: FuncId,
    may_be_same: impl Fn(VarId) -> bool,
) -> Option<PixelOnly> {
    let used = names::used(program, Item::Func(root));
    let funcs: Vec<FuncId> = (used.into_iter())
        .filter_map(|i| match i {
            Item::Func(f) => Some(f),
            _ => None,
        })
        .collect();
    // Without one there is nothing to follow.
    if !funcs.iter().any(|f| reads(&program.funcs[f.0])) {
        return None;
    }
    // Each is behind those it calls.
    let mut known: Vec<Option<Known>> = vec![None; program.funcs.len()];
    for f in funcs {
        known[f.0] = Some(look(program, f, &known));
    }
    let all = known[root.0].take()?.reads;
    let mut out = PixelOnly {
        first: all.first()?.clone(),
        ..PixelOnly::default()
    };
    for r in all {
        if r.under.differs || r.under.params.iter().any(|p| !may_be_same(VarId(*p))) {
            out.wrong.get_or_insert(r);
            continue;
        }
        for p in r.under.params {
            if !out.uniform.contains(&VarId(p)) {
                out.uniform.push(VarId(p));
            }
        }
    }
    Some(out)
}

fn is_read(e: &Expr) -> bool {
    matches!(e, Expr::Texture(TextureOp::Sample, ..))
}

/// Does `f` itself read a texture so?
fn reads(f: &Func) -> bool {
    struct Find(bool);
    impl super::ir::Visit for Find {
        fn expr(&mut self, e: &Expr) {
            self.0 |= is_read(e);
        }
    }
    let mut find = Find(false);
    super::ir::visit_stmts(&f.body, &mut find);
    find.0
}

fn look(program: &Program, f: FuncId, known: &[Option<Known>]) -> Known {
    let func = &program.funcs[f.0];
    let mut vars = vec![Depends::default(); func.vars.len()];
    for (k, v) in vars.iter_mut().enumerate().take(func.params) {
        v.params.push(k);
    }
    let mut look = Look {
        known,
        vars,
        result: Depends::default(),
        left: Depends::default(),
        loops: vec![],
        reads: vec![],
        at: func.span,
        changed: true,
    };
    // A variable may be read, in a loop, before the line that changes it.
    while look.changed {
        look.changed = false;
        look.reads.clear();
        look.left = Depends::default();
        look.stmts(&func.body, &Depends::default());
    }
    Known {
        reads: look.reads,
        result: look.result,
    }
}

struct Look<'k> {
    known: &'k [Option<Known>],
    vars: Vec<Depends>,
    result: Depends,
    /// Under what a `return` that was passed stands: only some may still be here.
    left: Depends,
    /// The same of the `break`s and `continue`s of each loop or `switch` around the line.
    loops: Vec<Depends>,
    reads: Vec<Read>,
    at: Span,
    changed: bool,
}

impl Look<'_> {
    /// What it depends on that the line under `cond` is come to.
    fn here(&self, cond: &Depends) -> Depends {
        let here = cond.clone().with(&self.left);
        self.loops.iter().fold(here, |all, l| all.with(l))
    }

    fn assign(&mut self, v: VarId, value: &Depends, cond: &Depends) {
        let all = value.clone().with(&self.here(cond));
        self.changed |= self.vars[v.0].add(&all);
    }

    fn list(&mut self, xs: &[Expr], cond: &Depends) -> Depends {
        xs.iter()
            .fold(Depends::default(), |all, x| all.with(&self.expr(x, cond)))
    }

    /// What `e` depends on; notes what is read in it.
    fn expr(&mut self, e: &Expr, cond: &Depends) -> Depends {
        match e {
            Expr::Lit(_) | Expr::Const(_) | Expr::Len(_) => Depends::default(),
            Expr::Var(v) => self.vars[v.0].clone(),
            Expr::Elem(array, x) => {
                let at = self.expr(x, cond);
                match array {
                    super::ir::Array::Const(_) => at,
                    super::ir::Array::Local(v) => at.with(&self.vars[v.0]),
                    super::ir::Array::Buffer(_) => Depends::differs(),
                }
            }
            Expr::Unary(_, x)
            | Expr::Convert(_, x)
            | Expr::Bits(_, x)
            | Expr::Part(x, ..)
            | Expr::Column(x, _)
            | Expr::Load(_, x)
            | Expr::Store(_, x)
            | Expr::Field(x, ..) => self.expr(x, cond),
            Expr::Binary(op, a, b) => {
                let a = self.expr(a, cond);
                // The right side of these isn't evaluated always.
                let cond = match op {
                    super::ir::BinOp::And | super::ir::BinOp::Or => cond.clone().with(&a),
                    _ => cond.clone(),
                };
                let b = self.expr(b, &cond);
                a.with(&b)
            }
            Expr::Select(xs) => self.list(&xs[..], cond),
            Expr::Nth(xs) => self.list(&xs[..], cond),
            Expr::Builtin(_, xs)
            | Expr::Make(_, xs)
            | Expr::Vec(_, xs)
            | Expr::List(_, xs)
            | Expr::Held(_, xs)
            | Expr::Ints(_, xs)
            | Expr::Bools(_, xs)
            | Expr::Mat(_, xs) => self.list(xs, cond),
            Expr::Texture(op, _, _, xs) => {
                let of = self.list(xs, cond);
                if *op == TextureOp::Sample {
                    let under = self.here(cond);
                    self.reads.push(Read {
                        way: vec![self.at],
                        under,
                    });
                }
                match op {
                    TextureOp::Size | TextureOp::Layers | TextureOp::Samples => of,
                    _ => Depends::differs(),
                }
            }
            Expr::Call(f, xs) => self.call(*f, xs, cond),
            Expr::AtomicAdd(_, xs) => {
                self.list(&xs[..], cond);
                Depends::differs()
            }
        }
    }

    fn call(&mut self, f: FuncId, args: &[Expr], cond: &Depends) -> Depends {
        let args: Vec<Depends> = args.iter().map(|a| self.expr(a, cond)).collect();
        let Some(known) = self.known[f.0].as_ref() else {
            return Depends::differs();
        };
        // What depends on a parameter of `f` depends on what is passed for it.
        let passed = |d: &Depends| {
            let own = Depends {
                params: vec![],
                differs: d.differs,
            };
            (d.params.iter()).fold(own, |all, p| {
                args.get(*p).map_or(all.clone(), |a| all.with(a))
            })
        };
        let here = self.here(cond);
        for r in &known.reads {
            let mut way = vec![self.at];
            way.extend(&r.way);
            self.reads.push(Read {
                way,
                under: passed(&r.under).with(&here),
            });
        }
        passed(&known.result)
    }

    fn stmts(&mut self, stmts: &[Stmt], cond: &Depends) {
        for s in stmts {
            self.at = s.span;
            self.stmt(s, cond);
        }
    }

    fn stmt(&mut self, s: &Stmt, cond: &Depends) {
        match &s.kind {
            StmtKind::Let(v, init) => {
                let value = init.as_ref().map(|e| self.expr(e, cond));
                if let Some(value) = value {
                    self.assign(*v, &value, cond);
                }
            }
            StmtKind::Assign(place, _, e) => {
                let value = self.expr(e, cond);
                match place {
                    Place::Var(v) => self.assign(*v, &value, cond),
                    // One of its elements, and which may differ.
                    Place::Item(v, i) => {
                        let which = self.expr(i, cond);
                        self.assign(*v, &value.with(&which), cond);
                    }
                    Place::Elem(_, i) => {
                        self.expr(i, cond);
                    }
                }
            }
            StmtKind::StoreTexel(_, at, layer, color) => {
                self.expr(at, cond);
                if let Some(layer) = layer {
                    self.expr(layer, cond);
                }
                self.expr(color, cond);
            }
            StmtKind::Call(f, xs) => {
                self.call(*f, xs, cond);
            }
            StmtKind::If(c, a, b) => {
                let under = cond.clone().with(&self.expr(c, cond));
                self.stmts(a, &under);
                self.stmts(b, &under);
            }
            StmtKind::Loop(l) => self.loop_stmt(l, cond),
            StmtKind::Switch(x, cases, other) => {
                let under = cond.clone().with(&self.expr(x, cond));
                self.loops.push(Depends::default());
                for c in cases {
                    self.stmts(&c.body, &under);
                }
                self.stmts(other, &under);
                // A `break` ends its case, and all go on together behind the `switch`.
                self.loops.pop();
            }
            StmtKind::Break | StmtKind::Continue => {
                let under = self.here(cond);
                // A `continue` in a `switch` leaves it for the loop around it.
                for l in &mut self.loops {
                    l.add(&under);
                }
            }
            StmtKind::Discard { leaves: false } => {}
            StmtKind::Discard { leaves: true } => {
                let under = self.here(cond);
                self.left.add(&under);
            }
            StmtKind::Return(e) => {
                let value = e.as_ref().map(|e| self.expr(e, cond)).unwrap_or_default();
                let under = self.here(cond);
                self.changed |= self.result.add(&value.with(&under));
                self.left.add(&under);
            }
        }
    }

    fn loop_stmt(&mut self, l: &Loop, cond: &Depends) {
        self.stmts(l.init.as_slice(), cond);
        // What leaves the loop below in one turn is above in the next: the second time all of it is
        // known, and only what is read then counts.
        let mut under = Depends::default();
        loop {
            let (reads, left) = (self.reads.len(), self.left.clone());
            self.loops.push(under.clone());
            self.stmts(&l.before, cond);
            let mut inside = cond.clone();
            for c in l.cond.iter().chain(&l.again) {
                let c = self.expr(c, cond);
                inside.add(&c);
            }
            if let Some(own) = self.loops.last_mut() {
                own.add(&inside);
            }
            self.stmts(&l.body, &inside);
            self.stmts(&l.step, &inside);
            let after = self.loops.pop().unwrap_or_default().with(&self.left);
            if after == under {
                return;
            }
            under = after;
            self.reads.truncate(reads);
            self.left = left.with(&self.left);
        }
    }
}
