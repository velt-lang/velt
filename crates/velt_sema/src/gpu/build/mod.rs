//! The check of `@gpu` functions, which gives their checked form ([`super::ir`]): a walk over the
//! bodies of the marked functions and of all they call, with type arguments put in and arrays
//! followed to the parameters of the marked function. Whatever a graphics card lacks is an error
//! where it is written, naming the way from the marked function; what is left has a printed form.

mod arrays;
mod call;
mod constant;
mod discard;
mod expr;
mod leave;
mod loops;
mod math;
mod ops;
mod own;
mod pixels;
mod shared;
mod sign;
mod split;
mod stmt;
mod structs;
mod taken;
mod textures;
mod vectors;
mod words;
mod written;

use rustc_hash::FxHashMap;
use velt_common::{Diagnostic, Span};

use super::ir::{
    self, Array, Buffer, ConstId, Expr, FuncId, Handle, Lit, Stmt, StmtKind, StructId, Ty, VarId,
};
use crate::ctx::Ctx;
use crate::hir::{self, Def, DefId, FloatTy, IntTy, LitValue, LocalId, TyId, TyKind};

/// An error was reported: what depends on it is skipped.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reported;
type R<T> = Result<T, Reported>;

/// A marked function's checked form.
#[derive(Clone, Debug)]
pub(crate) struct Root {
    pub def: DefId,
    pub func: FuncId,
    /// It is split at its loop.
    pub split: Option<Runs>,
    /// The elements for each run in the arrays that have some, by their place in `def`.
    pub per_run: FxHashMap<u32, u32>,
    /// It reads a texture without a level, so it runs for pixels only, and these parameters have to
    /// be the same for all of them ([`super::level`]).
    pub pixel_only: Option<Vec<VarId>>,
    /// It returns `null` somewhere: no colour ([`discard`]).
    pub discards: bool,
}

/// The parameters of a function that is split at its loop, each named as the loop's variable.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Runs {
    /// The number of the run; in a loop over pixels the column.
    pub number: VarId,
    pub row: Option<VarId>,
    pub layer: Option<VarId>,
    /// Which parameter of the function gives how many there are.
    pub count: u32,
}

/// A function on the way from the marked one to the code being checked.
struct Frame {
    def: DefId,
    name: String,
    /// The call in the frame before it.
    call: Span,
    /// std's, or made of a signature of a function with overloads: its code is not the program's to
    /// read, so an error in it is told at the call.
    told_at_call: bool,
}

/// A checked expression.
#[derive(Clone, Debug)]
struct Val {
    e: Expr,
    ty: Ty,
    /// Its value, when it is made of constants only.
    known: Option<Lit>,
}

/// What a local variable of the HIR is.
#[derive(Clone, Copy, Debug)]
enum Slot {
    Var(VarId),
    Array(Array),
    /// Its declaration was an error.
    Bad,
}

/// What a `break` or `continue` may leave.
#[derive(Default)]
struct Target {
    label: Option<String>,
    is_loop: bool,
    /// A `break` leaves it.
    broken: bool,
    /// The loop whose turns are the runs ([`split`]).
    split: bool,
    /// What says from inside another loop or `switch` that it is left, or goes on ([`leave`]).
    leaves: Option<VarId>,
    goes_on: Option<VarId>,
    /// What stands behind it then, of those for a target around it.
    behind: Vec<leave::Behind>,
}

/// The function being checked.
#[derive(Default)]
struct Body {
    type_args: Vec<TyId>,
    slots: FxHashMap<LocalId, Slot>,
    locals: Vec<hir::LocalDef>,
    vars: Vec<ir::Var>,
    /// The value of each variable that is declared as a constant's and never assigned.
    known: Vec<Option<Lit>>,
    /// The variables never assigned again that can't be below 0 ([`sign`]).
    signs: FxHashMap<VarId, sign::Sign>,
    out: Vec<Stmt>,
    targets: Vec<Target>,
    returns: usize,
    /// It returns a colour or `null` ([`discard`]), and whether it does return `null`.
    colors: bool,
    discards: bool,
    writes: bool,
    /// Where the statement being checked stands.
    at: Option<Span>,
    /// What each variable is: itself, or for `const k = i * 4`, that of `i`.
    lines: Vec<own::Line>,
    /// The variables that are `row * width + column`.
    grids: FxHashMap<VarId, own::Grid>,
    /// The largest number each variable is where the code being checked stands, when it is a whole
    /// one from 0 and that is known.
    most: Vec<Option<u32>>,
    /// The variables that loops count with.
    counts: FxHashMap<LocalId, loops::Count>,
    /// What sema keeps in a constant of its own around an operator of vectors, written where it is
    /// read ([`vectors`]).
    held: FxHashMap<LocalId, Val>,
    /// The constants that hold a place in an array as a `number`, and whether a `u32` is always that
    /// number.
    places: FxHashMap<LocalId, bool>,
    touched: own::Touched,
    split: Option<split::Split>,
    /// The constants that are the place of a pixel.
    spots: FxHashMap<VarId, pixels::Spot>,
}

/// The most copies of one function: three arrays passed in any order down a chain of helpers make 6,
/// eight would make 40,320.
const MOST_COPIES: usize = 256;

type Key = (DefId, Vec<TyId>, Vec<Array>);

pub(crate) struct Builder<'c, 'm> {
    cx: &'c mut Ctx<'m>,
    pub program: ir::Program,
    instances: FxHashMap<Key, R<FuncId>>,
    consts: FxHashMap<DefId, R<ConstId>>,
    /// `None`: one that holds what no graphics card has.
    structs: FxHashMap<TyId, Option<StructId>>,
    frames: Vec<Frame>,
    f: Body,
    touched: Vec<own::Touched>,
    /// What sema keeps for a constant whose fields are in another order, by its own locals
    /// ([`Self::written_out`]).
    written: FxHashMap<LocalId, Val>,
    /// The names of the arrow functions that constants hold.
    arrows: FxHashMap<DefId, String>,
    /// What `root` splits, once it is checked.
    split: Option<split::Split>,
    /// `root` returns `null` somewhere.
    discards: bool,
    /// Where `root` calls `atomicAdd` first.
    takes: Option<Span>,
    /// What an error in std's code says, for the call that led there.
    in_std: Option<String>,
}

impl<'c, 'm> Builder<'c, 'm> {
    pub(crate) fn new(cx: &'c mut Ctx<'m>) -> Self {
        Builder {
            cx,
            program: ir::Program::default(),
            instances: FxHashMap::default(),
            consts: FxHashMap::default(),
            structs: FxHashMap::default(),
            frames: vec![],
            f: Body::default(),
            touched: vec![],
            written: FxHashMap::default(),
            arrows: FxHashMap::default(),
            split: None,
            discards: false,
            takes: None,
            in_std: None,
        }
    }

    /// Checks the marked function `d`; `None` when it has errors.
    pub(crate) fn root(&mut self, d: DefId) -> Option<Root> {
        let Some(Def::Fn(f)) = &self.cx.defs[d.0 as usize] else {
            return None;
        };
        let params: Vec<TyId> = f.params.iter().map(|p| p.ty).collect();
        let arrays = (0u32..).zip(&params).filter(|(_, t)| self.is_bound(**t));
        let arrays = arrays
            .map(|(param, _)| Array::Buffer(Buffer { root: d, param }))
            .collect();
        let span = self.cx.fn_info(d).name_span;
        self.split = None;
        self.discards = false;
        self.takes = None;
        let func = self.instance((d, vec![], arrays), span).ok()?;
        let split = self.split.take();
        self.no_bool_in_block(d, func).ok()?;
        // The number of the run is among the plain values, before or after them.
        let index = (self.cx.gpu.indices.iter()).find_map(|(f, k)| (*f == d).then_some(*k));
        let index = index.map(|k| {
            let before = params.iter().take(k as usize);
            VarId(before.filter(|t| !self.is_bound(**t)).count())
        });
        let frame = |s: &Self| Frame {
            def: d,
            name: s.program.funcs[func.0].name.clone(),
            call: span,
            told_at_call: false,
        };
        let discards = std::mem::take(&mut self.discards);
        if discards {
            discard::keep_pixels(&mut self.program, func);
        }
        let runs = match (&split, index) {
            (Some(_), _) => Some("in a loop whose turns are the runs"),
            (None, Some(_)) => Some("in a function that numbers its runs with `@index`"),
            (None, None) => None,
        };
        let root = frame(self);
        if let (true, Some(why)) = (discards, runs) {
            let msg = format!("`{}` returns `null`, a pixel without a colour, {why}: this can't run on the graphics card", root.name);
            let d = Diagnostic::error(msg, span).with_note(
                "a colour, or none, is what a function for pixels gives: write to an array instead",
            );
            self.frames.push(root);
            self.tell(d);
            self.frames.pop();
            return None;
        }
        let pixel_only = self.pixel_only(root, func, runs, discards).ok()?;
        let pixel_only = pixel_only.or(discards.then(Vec::new));
        let per_run = match split.as_ref().map(|s| s.run).or(index) {
            Some(run) => {
                let root = frame(self);
                let name = split.as_ref().map(|s| s.name.clone());
                let row = split.as_ref().and_then(|s| s.row.as_ref()).map(|r| r.run);
                let layer = split.as_ref().and_then(|s| s.layer.as_ref()).map(|r| r.run);
                self.own(root, func, (run, row, layer), name).ok()?
            }
            None if self.takes.is_some() => {
                self.takes_without_runs(frame(self));
                return None;
            }
            None => FxHashMap::default(),
        };
        Some(Root {
            def: d,
            func,
            split: split.map(|s| Runs {
                number: s.run,
                row: s.row.map(|r| r.run),
                layer: s.layer.map(|r| r.run),
                count: s.count,
            }),
            per_run,
            pixel_only,
            discards,
        })
    }

    fn is_array(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Array(_))
    }

    /// The texture or sampler of velt/gpu that `t` is.
    fn handle(&self, t: TyId) -> Option<Handle> {
        let TyKind::Adt(d, _) = self.cx.ty.kind(t) else {
            return None;
        };
        (self.cx.gpu.handles.iter()).find_map(|(h, handle)| (h == d).then_some(*handle))
    }

    /// Is a parameter of type `t` a variable of the module there, which each function names: an
    /// array, a texture or a sampler?
    fn is_bound(&self, t: TyId) -> bool {
        self.is_array(t) || self.handle(t).is_some()
    }

    /// The checked form of a function called at `call` with its type arguments and arrays.
    fn instance(&mut self, key: Key, call: Span) -> R<FuncId> {
        if let Some(done) = self.instances.get(&key) {
            return *done;
        }
        let (d, type_args, arrays) = key.clone();
        let def = match &self.cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) => f.clone(),
            _ => return Err(self.refuse("calls native code", call)),
        };
        let told_at_call = self.called_std(d) || self.is_signature(d);
        if self.instances.keys().filter(|k| k.0 == d).count() >= MOST_COPIES {
            let does = format!(
                "calls `{}` with more than {MOST_COPIES} combinations of arrays or types",
                self.fn_name(d, &def.name)
            );
            return Err(self.refuse_with(&does, call, |d| {
                d.with_note("each is printed as a function of its own")
            }));
        }
        self.frames.push(Frame {
            def: d,
            name: self.fn_name(d, &def.name),
            call,
            told_at_call,
        });
        let outer = std::mem::take(&mut self.f);
        self.f.type_args = type_args;
        self.f.locals = def.body.locals.clone();
        let built = self.function(&def, &arrays);
        self.f = outer;
        self.frames.pop();
        self.instances.insert(key, built);
        built
    }

    fn function(&mut self, def: &hir::FnDef, arrays: &[Array]) -> R<FuncId> {
        if def.is_async || def.is_generator {
            let kind = if def.is_async {
                "`async`"
            } else {
                "a generator"
            };
            return Err(self.refuse(&format!("is {kind}"), def.span));
        }
        let mut arrays = arrays.iter().peekable();
        let mut bad = None;
        for p in &def.params {
            let made = match (self.is_bound(p.ty), arrays.next_if(|_| self.is_bound(p.ty))) {
                (true, Some(a)) => self.array_param(p, *a),
                (true, None) => Err(Reported),
                (false, _) => self.value_param(p),
            };
            bad = bad.or(made.err());
        }
        let pixels = self.is_split(def) && self.writes_texture(def);
        let run = (self.is_split(def) && !pixels).then(|| self.run_param(def));
        let pixels = pixels.then(|| self.pixel_params(def));
        let params = self.f.vars.len();
        let color = self.color_of(def.ret);
        if self.frames.len() == 1 && self.gives_undefined(def.ret) {
            return Err(self.refuse_with("returns `undefined`", def.span, |d| {
                d.with_note("a pixel without a colour is `null`: write `| null`, and return that")
            }));
        }
        self.f.colors = color.is_some();
        let ret = match self.sub(color.unwrap_or(def.ret)) {
            t if matches!(self.cx.ty.kind(t), TyKind::Unit | TyKind::Never) => Ok(None),
            t => self.ty(t, "returns something that", def.span).map(Some),
        };
        let body = match (run, pixels) {
            (Some(run), _) => self.split_body(def, run),
            (None, Some(runs)) => self.pixels_body(def, runs),
            (None, None) => self.block(&def.body.block),
        };
        let (ret, mut body) = (ret?, body?);
        if let Some(bad) = bad {
            return Err(bad);
        }
        if run.is_some() || pixels.is_some() {
            self.split = self.f.split.take();
        }
        self.discards |= self.f.discards;
        self.touched.push(std::mem::take(&mut self.f.touched));
        let mut vars = std::mem::take(&mut self.f.vars);
        super::kept::keep(&self.program, &mut vars, &mut body);
        self.program.funcs.push(ir::Func {
            name: self.frames.last().map_or(String::new(), |f| f.name.clone()),
            params,
            vars,
            ret,
            body,
            writes: self.f.writes,
            span: def.span,
        });
        Ok(FuncId(self.program.funcs.len() - 1))
    }

    fn array_param(&mut self, p: &hir::Param, a: Array) -> R<()> {
        if let Some(handle) = self.handle(p.ty) {
            if let Array::Buffer(b) = a {
                self.program.handles.insert(b, handle);
            }
            self.f.slots.insert(p.local, Slot::Array(a));
            return Ok(());
        }
        let elem = match self.cx.ty.kind(p.ty) {
            TyKind::Array(e) => *e,
            _ => p.ty,
        };
        let elem = self.sub(elem);
        let local = self.f.locals[p.local.0 as usize].clone();
        self.f.slots.insert(p.local, Slot::Bad);
        if matches!(self.cx.ty.kind(elem), TyKind::Bool) && matches!(a, Array::Buffer(_)) {
            let msg = format!(
                "`{}` is a `bool[]`, which can't lie in the graphics card's memory",
                local.name
            );
            let d = Diagnostic::error(msg, local.span)
                .with_note("a `bool` is a byte in Velt's memory and has no place in a buffer there: write `u32[]`, with 0 and 1");
            return Err(self.tell(d));
        }
        let ty = self.ty(elem, "takes an array whose element", local.span)?;
        if let Array::Buffer(b) = a {
            if let Some(field) = self.bool_field(ty) {
                let does = format!(
                    "takes an array of `{}`, whose field `{field}` is a `bool`",
                    self.cx.display(elem)
                );
                return Err(self.refuse_with(&does, local.span, |d| {
                    d.with_note("a `bool` is a byte in Velt's memory and has no place in a buffer there: make it a `u32`, with 0 and 1")
                }));
            }
            self.program.buffers.insert(b, ty);
        }
        self.f.slots.insert(p.local, Slot::Array(a));
        Ok(())
    }

    fn value_param(&mut self, p: &hir::Param) -> R<()> {
        let local = self.f.locals[p.local.0 as usize].clone();
        self.f.slots.insert(p.local, Slot::Bad);
        let ty = self.ty(p.ty, "has a parameter that", local.span)?;
        let v = self.var(&local.name, ty, local.mutable, None);
        self.f.slots.insert(p.local, Slot::Var(v));
        Ok(())
    }

    fn var(&mut self, name: &str, ty: Ty, mutable: bool, known: Option<Lit>) -> VarId {
        // The names sema makes up (`<case>`, `#e8`) mean nothing to a reader.
        let made = name.starts_with(['<', '#']) || name.is_empty();
        self.f.vars.push(ir::Var {
            name: if made { "t".into() } else { name.into() },
            ty,
            mutable,
            len: None,
            form: None,
        });
        self.f.known.push(known.filter(|_| !mutable));
        let var = VarId(self.f.vars.len() - 1);
        self.f.lines.push(own::Line::of(var));
        self.f.most.push(None);
        var
    }

    /// `t` with the function's type arguments put in.
    fn sub(&mut self, t: TyId) -> TyId {
        if self.f.type_args.is_empty() {
            return t;
        }
        let args = std::mem::take(&mut self.f.type_args);
        let t = self.cx.subst(t, &args);
        self.f.type_args = args;
        t
    }

    /// The type of the graphics card `t` is, if it is one.
    fn plain_ty(&mut self, t: TyId) -> Option<Ty> {
        let t = self.sub(t);
        Some(match self.cx.ty.kind(t) {
            TyKind::Bool | TyKind::Literal(LitValue::Bool(_)) => Ty::Bool,
            TyKind::Int(IntTy::I32) | TyKind::Literal(LitValue::Int(IntTy::I32, _)) => Ty::I32,
            TyKind::Int(IntTy::U32) | TyKind::Literal(LitValue::Int(IntTy::U32, _)) => Ty::U32,
            TyKind::Float(FloatTy::F32) | TyKind::Literal(LitValue::Float(FloatTy::F32, _)) => {
                Ty::F32
            }
            _ => {
                return self
                    .vector_ty(t)
                    .or_else(|| self.struct_id(t).map(Ty::Struct))
            }
        })
    }

    /// [`Self::plain_ty`], or an error at `span` that the function `does` (`reads an element that`) one there is
    /// none of.
    fn ty(&mut self, t: TyId, does: &str, span: Span) -> R<Ty> {
        match self.plain_ty(t) {
            Some(t) => Ok(t),
            None => {
                let t = self.sub(t);
                if matches!(self.cx.ty.kind(t), TyKind::Error) {
                    return Err(Reported);
                }
                let what = self.type_text(t);
                let note = self.type_note(t);
                Err(self.refuse_with(&format!("{does} {what}"), span, |d| {
                    written::with_note(d, note)
                }))
            }
        }
    }

    /// What a value of type `t` is, in an error: "is a string".
    fn type_text(&self, t: TyId) -> String {
        match self.cx.ty.kind(t) {
            TyKind::Str | TyKind::Literal(LitValue::Str(_)) => "is a string".into(),
            TyKind::Float(FloatTy::F64) | TyKind::Literal(LitValue::Float(FloatTy::F64, _)) => {
                "is an `f64`".into()
            }
            TyKind::Array(_) => "is an array".into(),
            TyKind::Tuple(_) => "is a tuple".into(),
            TyKind::FnPtr { .. } | TyKind::Closure(_) => "is a function".into(),
            TyKind::Promise(..) => "is a promise".into(),
            _ => format!("is of type `{}`", self.cx.display(t)),
        }
    }

    // ---- Errors

    /// The function being checked `does` (`makes a string`) what no graphics card can.
    fn refuse(&mut self, does: &str, span: Span) -> Reported {
        self.refuse_with(does, span, |d| d)
    }

    fn refuse_with(
        &mut self,
        does: &str,
        span: Span,
        more: impl FnOnce(Diagnostic) -> Diagnostic,
    ) -> Reported {
        let name = self.frames.last().map_or("", |f| f.name.as_str());
        let msg = format!("`{name}` {does}: this can't run on the graphics card");
        self.tell(more(Diagnostic::error(msg, span)))
    }

    /// Reports `d`, once, with the way from the marked function; in std's code it is kept for
    /// the call that led there.
    fn tell(&mut self, d: Diagnostic) -> Reported {
        if self.frames.last().is_some_and(|f| f.told_at_call) {
            self.in_std.get_or_insert(d.message);
            return Reported;
        }
        let at = d.labels.first().map_or(Span::DUMMY, |l| l.span);
        // Told by the types' check, or on the way from another marked function.
        let covers = |x: Span| {
            x.file == at.file && (x.lo == at.lo || x.lo <= at.lo && at.hi <= x.hi && x.hi > x.lo)
        };
        let told =
            |x: &Diagnostic| x.is_error() && x.labels.first().is_some_and(|l| covers(l.span));
        if !self.cx.diags.iter().any(told) {
            let way = way(&self.frames);
            self.cx.error(d.with_note(way));
        }
        Reported
    }

    // ---- Statements made on the way

    fn emit(&mut self, kind: StmtKind) {
        let span = self.f.at.unwrap_or(Span::DUMMY);
        self.f.out.push(Stmt { kind, span });
    }

    /// The statements `run` makes, apart from those of now.
    fn apart<T>(&mut self, run: impl FnOnce(&mut Self) -> R<T>) -> R<(Vec<Stmt>, T)> {
        let outer = std::mem::take(&mut self.f.out);
        let done = run(self);
        let made = std::mem::replace(&mut self.f.out, outer);
        done.map(|t| (made, t))
    }

    /// `v` in a variable of its own, declared before statement `at`; gives the place after it.
    fn keep(&mut self, v: &mut Val, at: usize) -> usize {
        let var = self.var("", v.ty, false, v.known);
        self.is_line(var, &v.e);
        self.learn_sign(var, &v.e);
        let e = std::mem::replace(&mut v.e, Expr::Var(var));
        let span = self.f.at.unwrap_or(Span::DUMMY);
        let kind = StmtKind::Let(var, Some(e));
        self.f.out.insert(at, Stmt { kind, span });
        at + 1
    }

    /// Statements came after statement `at` that may change what `vals`, evaluated before them,
    /// read: keeps those that read anything.
    fn keep_before(&mut self, vals: &mut [Val], mut at: usize) {
        for v in vals {
            if !self.stays(&v.e) {
                at = self.keep(v, at);
            }
        }
    }

    /// Is `e` the same whenever it is evaluated?
    fn stays(&self, e: &Expr) -> bool {
        match e {
            Expr::Lit(_) | Expr::Const(_) | Expr::Len(_) => true,
            Expr::Var(v) => !self.f.vars[v.0].mutable,
            Expr::Unary(_, x)
            | Expr::Convert(_, x)
            | Expr::Bits(_, x)
            | Expr::Part(x, ..)
            | Expr::Column(x, _)
            | Expr::Load(.., x)
            | Expr::Store(.., x) => self.stays(x),
            Expr::Binary(_, a, b) => self.stays(a) && self.stays(b),
            Expr::Field(x, ..) => self.stays(x),
            Expr::Select(xs) => xs.iter().all(|x| self.stays(x)),
            Expr::Nth(xs) => xs.iter().all(|x| self.stays(x)),
            // Nothing writes to a texture that is read.
            Expr::Builtin(_, xs)
            | Expr::Make(_, xs)
            | Expr::Vec(_, xs)
            | Expr::List(_, xs)
            | Expr::Ints(_, xs)
            | Expr::Bools(_, xs)
            | Expr::Texture(.., xs)
            | Expr::Mat(_, xs) => xs.iter().all(|x| self.stays(x)),
            Expr::Elem(Array::Const(_), i) => self.stays(i),
            Expr::Elem(Array::Buffer(_) | Array::Local(_), _) => false,
            Expr::Call(..) | Expr::AtomicAdd(..) => false,
        }
    }
}

/// How the marked function comes to call the last of `frames`.
fn way(frames: &[Frame]) -> String {
    let Some((marked, called)) = frames.split_first() else {
        return String::new();
    };
    let mut names: Vec<String> = (called.iter().rev().skip(1))
        .map(|f| format!("called from `{}`", f.name))
        .collect();
    match called.is_empty() {
        true => format!("`{}` is marked `@gpu`", marked.name),
        false => {
            names.push(format!("called from `{}`, marked `@gpu`", marked.name));
            names.join(", ")
        }
    }
}
