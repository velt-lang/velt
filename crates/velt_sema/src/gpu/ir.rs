//! What a `@gpu` function is once it is checked: a small typed form that holds nothing a graphics
//! card lacks, which every printer ([`super::target`]) reads. Expressions have no effects: a call
//! that writes to a buffer, or a part evaluated only sometimes that holds a call, is a statement
//! before them ([`super::build`]), so a printer never has to think of the order of evaluation.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::hir::DefId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Ty {
    F32,
    I32,
    U32,
    Bool,
    /// Two, three or four `F32`. Where it lies in memory, as an element of a buffer or a field of a
    /// struct, it is its numbers ([`Item::Memory`]), which the graphics card's own type isn't: that
    /// is aligned to 8 or 16. [`Expr::Load`] and [`Expr::Store`] make one of the other.
    Vec(u8),
    Struct(StructId),
}

impl Ty {
    pub(crate) fn is_int(self) -> bool {
        matches!(self, Ty::I32 | Ty::U32)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Lit {
    F32(f32),
    I32(i32),
    U32(u32),
    Bool(bool),
}

impl Lit {
    pub(crate) fn ty(self) -> Ty {
        match self {
            Lit::F32(_) => Ty::F32,
            Lit::I32(_) => Ty::I32,
            Lit::U32(_) => Ty::U32,
            Lit::Bool(_) => Ty::Bool,
        }
    }
}

/// Index into [`Program::structs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct StructId(pub usize);
/// Index into [`Program::consts`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct ConstId(pub usize);
/// Index into [`Program::funcs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct FuncId(pub usize);
/// Index into [`Func::vars`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct VarId(pub usize);

/// An array parameter of a marked function: a buffer, which every helper names directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Buffer {
    pub root: DefId,
    pub param: u32,
}

/// What an array expression stands for: known where it is used, as arrays are only passed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Array {
    Buffer(Buffer),
    /// A table of the module.
    Const(ConstId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnOp {
    Neg,
    Not,
    BitNot,
}

/// Both operands have one type, and so has the result but for comparisons, which give `Bool`; a
/// shift's count is a `U32`. `And` and `Or` hold no call on their right ([`Expr::has_call`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    And,
    Or,
}

impl BinOp {
    pub(crate) fn compares(self) -> bool {
        use BinOp::*;
        matches!(self, Eq | NotEq | Lt | LtEq | Gt | GtEq)
    }
}

/// A function every graphics card has, on `f32`s and vectors of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Builtin {
    Abs,
    Acos,
    Acosh,
    Asin,
    Asinh,
    Atan,
    Atan2,
    Atanh,
    Ceil,
    Cos,
    Cosh,
    Exp,
    Floor,
    Log,
    Log2,
    Max,
    Min,
    Pow,
    Sign,
    Sin,
    Sinh,
    Sqrt,
    Tan,
    Tanh,
    Trunc,
    // On vectors only.
    Cross,
    Distance,
    Dot,
    /// Is each part of one that of the other? A `Bool`.
    Equal,
    Fract,
    Length,
    Mix,
    Normalize,
    Reflect,
    Step,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Expr {
    Lit(Lit),
    Const(ConstId),
    Var(VarId),
    /// `array[index]`, the index an `I32` or a `U32`.
    Elem(Array, Box<Expr>),
    /// A buffer's number of elements, a `U32`.
    Len(Buffer),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    /// `value` as another type: numbers of 32 bits keep their bits, an `F32` is cut off towards 0
    /// and kept in range, a `Bool` is 0 or 1.
    Convert(Ty, Box<Expr>),
    /// The bits of `value` as another type: an `F32`'s as a `U32`, and back.
    Bits(Ty, Box<Expr>),
    /// `cond ? then : els`, no structs, neither holding a call: both may be evaluated.
    Select(Box<[Expr; 3]>),
    Builtin(Builtin, Vec<Expr>),
    /// A vector of so many parts: of numbers and smaller vectors, or of one number for all.
    Vec(u8, Vec<Expr>),
    /// So many parts of a vector from this one on, or one number of a vector in memory.
    Part(Box<Expr>, u8, u8),
    /// The vector of so many parts whose numbers lie in memory.
    Load(u8, Box<Expr>),
    /// The numbers of a vector of so many parts, for memory.
    Store(u8, Box<Expr>),
    /// A struct with these values of its fields, in their order.
    Make(StructId, Vec<Expr>),
    /// A field of a value of the struct, by its place.
    Field(Box<Expr>, StructId, u32),
    /// A call of a function that writes nothing.
    Call(FuncId, Vec<Expr>),
}

impl Expr {
    /// Does it call a function of the program (which may take long, or for ever where the code
    /// around it says it isn't called)?
    pub(crate) fn has_call(&self) -> bool {
        match self {
            Expr::Lit(_) | Expr::Const(_) | Expr::Var(_) | Expr::Len(_) => false,
            Expr::Elem(_, x)
            | Expr::Unary(_, x)
            | Expr::Convert(_, x)
            | Expr::Bits(_, x)
            | Expr::Part(x, ..)
            | Expr::Load(_, x)
            | Expr::Store(_, x)
            | Expr::Field(x, ..) => x.has_call(),
            Expr::Binary(_, a, b) => a.has_call() || b.has_call(),
            Expr::Select(xs) => xs.iter().any(Expr::has_call),
            Expr::Builtin(_, xs) | Expr::Make(_, xs) | Expr::Vec(_, xs) => {
                xs.iter().any(Expr::has_call)
            }
            Expr::Call(..) => true,
        }
    }

    /// May it be written more than once: a name, a number, a part of a variable, or a vector of
    /// such?
    pub(crate) fn is_short(&self) -> bool {
        match self {
            Expr::Lit(_) | Expr::Const(_) | Expr::Var(_) => true,
            Expr::Part(x, ..) => matches!(**x, Expr::Var(_)),
            Expr::Vec(_, xs) => xs.iter().all(Expr::is_short),
            _ => false,
        }
    }

    /// Is it made of constants alone? The other side works such a one out while it makes the
    /// program, and refuses one that overflows.
    pub(crate) fn is_constant(&self) -> bool {
        match self {
            Expr::Lit(_) | Expr::Const(_) => true,
            Expr::Var(_) | Expr::Len(_) | Expr::Call(..) => false,
            Expr::Elem(a, x) => matches!(a, Array::Const(_)) && x.is_constant(),
            Expr::Unary(_, x)
            | Expr::Convert(_, x)
            | Expr::Bits(_, x)
            | Expr::Part(x, ..)
            | Expr::Load(_, x)
            | Expr::Store(_, x)
            | Expr::Field(x, ..) => x.is_constant(),
            Expr::Binary(_, a, b) => a.is_constant() && b.is_constant(),
            Expr::Select(xs) => xs.iter().all(Expr::is_constant),
            Expr::Builtin(_, xs) | Expr::Make(_, xs) | Expr::Vec(_, xs) => {
                xs.iter().all(Expr::is_constant)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Place {
    Var(VarId),
    Elem(Buffer, Expr),
}

impl Place {
    /// The value the place holds.
    pub(crate) fn read(&self) -> Expr {
        match self {
            Place::Var(v) => Expr::Var(*v),
            Place::Elem(b, i) => Expr::Elem(Array::Buffer(*b), Box::new(i.clone())),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Stmt {
    pub kind: StmtKind,
    /// Where it stands in Velt.
    pub span: Span,
}

#[derive(Clone, Debug)]
pub(crate) enum StmtKind {
    /// Declares a variable; without a value it is assigned before it is read.
    Let(VarId, Option<Expr>),
    /// `place = value`, or `place op= value`.
    Assign(Place, Option<BinOp>, Expr),
    /// A call for what it does.
    Call(FuncId, Vec<Expr>),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    Loop(Box<Loop>),
    /// The scrutinee, an integer; the cases; what runs for any other value.
    Switch(Expr, Vec<Case>, Vec<Stmt>),
    /// Leaves the innermost loop or switch.
    Break,
    /// Goes on with the innermost loop.
    Continue,
    Return(Option<Expr>),
}

#[derive(Clone, Debug)]
pub(crate) struct Case {
    pub values: Vec<Lit>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

/// `init; loop { before; if (!cond) break; body; step; if (!again) break; }`, where a
/// [`StmtKind::Continue`] of the body goes to `step`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Loop {
    /// The variable a `for` declares.
    pub init: Option<Stmt>,
    /// What the condition needs evaluated before it.
    pub before: Vec<Stmt>,
    /// `None`: no condition.
    pub cond: Option<Expr>,
    pub body: Vec<Stmt>,
    pub step: Vec<Stmt>,
    /// The condition of a `do … while` whose body has a `continue`.
    pub again: Option<Expr>,
}

#[derive(Clone, Debug)]
pub(crate) struct Var {
    pub name: String,
    pub ty: Ty,
    /// Assigned after it is declared (for a parameter: at all).
    pub mutable: bool,
}

/// A `struct` of the program with its type arguments put in.
#[derive(Clone, Debug)]
pub(crate) struct Struct {
    pub name: String,
    /// Their names in Velt and their types; never none.
    pub fields: Vec<(String, Ty)>,
    pub span: Span,
}

/// A constant of the module.
#[derive(Clone, Debug)]
pub(crate) struct Const {
    pub name: String,
    pub ty: Ty,
    /// One value, or a table's.
    pub values: Vec<Lit>,
    pub table: bool,
    pub span: Span,
}

/// A function with its type arguments and the arrays it is called with put in: its parameters are
/// the first `params` of its variables.
#[derive(Clone, Debug)]
pub(crate) struct Func {
    pub name: String,
    pub params: usize,
    pub vars: Vec<Var>,
    pub ret: Option<Ty>,
    pub body: Vec<Stmt>,
    /// It, or a function it calls, writes to a buffer.
    pub writes: bool,
    pub span: Span,
}

/// Everything the marked functions of a program reach.
#[derive(Clone, Debug, Default)]
pub(crate) struct Program {
    /// The type of each buffer's elements.
    pub buffers: FxHashMap<Buffer, Ty>,
    /// Those that several runs may update at once: every use of one is a [`StmtKind::Assign`] with
    /// one of `+ - & | ^`, and its elements are whole numbers.
    pub atomic: FxHashSet<Buffer>,
    /// Each after those it holds.
    pub structs: Vec<Struct>,
    pub consts: Vec<Const>,
    pub funcs: Vec<Func>,
    /// Where velt/gpu declares its vectors, by their number of parts.
    pub vectors: FxHashMap<u8, Span>,
}

/// Something printed: a struct, a constant or a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Item {
    /// The numbers of a vector as they lie in memory.
    Memory(u8),
    /// The function that makes a vector of them, and the one that makes them of a vector.
    Load(u8),
    Store(u8),
    Struct(StructId),
    Const(ConstId),
    Func(FuncId),
}

/// Reads every expression and statement of a body, what is inside a node after the node.
pub(crate) trait Visit {
    fn expr(&mut self, _e: &Expr) {}
    fn stmt(&mut self, _s: &Stmt) {}
}

pub(crate) fn visit_expr(e: &Expr, v: &mut dyn Visit) {
    v.expr(e);
    match e {
        Expr::Lit(_) | Expr::Const(_) | Expr::Var(_) | Expr::Len(_) => {}
        Expr::Elem(_, x)
        | Expr::Unary(_, x)
        | Expr::Convert(_, x)
        | Expr::Bits(_, x)
        | Expr::Part(x, ..)
        | Expr::Load(_, x)
        | Expr::Store(_, x)
        | Expr::Field(x, ..) => visit_expr(x, v),
        Expr::Binary(_, a, b) => {
            visit_expr(a, v);
            visit_expr(b, v);
        }
        Expr::Select(xs) => xs.iter().for_each(|x| visit_expr(x, v)),
        Expr::Builtin(_, xs) | Expr::Make(_, xs) | Expr::Vec(_, xs) | Expr::Call(_, xs) => {
            xs.iter().for_each(|x| visit_expr(x, v))
        }
    }
}

pub(crate) fn visit_stmts(stmts: &[Stmt], v: &mut dyn Visit) {
    for s in stmts {
        v.stmt(s);
        match &s.kind {
            StmtKind::Let(_, e) | StmtKind::Return(e) => {
                e.iter().for_each(|e| visit_expr(e, v));
            }
            StmtKind::Assign(p, _, e) => {
                if let Place::Elem(_, i) = p {
                    visit_expr(i, v);
                }
                visit_expr(e, v);
            }
            StmtKind::Call(_, xs) => xs.iter().for_each(|x| visit_expr(x, v)),
            StmtKind::If(c, a, b) => {
                visit_expr(c, v);
                visit_stmts(a, v);
                visit_stmts(b, v);
            }
            StmtKind::Loop(l) => {
                visit_stmts(l.init.as_slice(), v);
                visit_stmts(&l.before, v);
                l.cond.iter().for_each(|e| visit_expr(e, v));
                visit_stmts(&l.body, v);
                visit_stmts(&l.step, v);
                l.again.iter().for_each(|e| visit_expr(e, v));
            }
            StmtKind::Switch(x, cases, other) => {
                visit_expr(x, v);
                cases.iter().for_each(|c| visit_stmts(&c.body, v));
                visit_stmts(other, v);
            }
            StmtKind::Break | StmtKind::Continue => {}
        }
    }
}
