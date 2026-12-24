//! What a `@gpu` function is once it is checked: a small typed form that holds nothing a graphics
//! card lacks, which every printer ([`super::target`]) reads. Expressions have no effects: a call
//! that writes to a buffer, or a part evaluated only sometimes that holds a call, is a statement
//! before them ([`super::build`]), so a printer never has to think of the order of evaluation.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use crate::hir::DefId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Ty {
    F32,
    I32,
    U32,
    Bool,
    /// Two, three or four `F32`. Where it lies in memory, as an element of a buffer or a field of a
    /// struct, it is its numbers ([`Item::Memory`]) unless the graphics card's own type lies there
    /// just so ([`Program::aligned`]): that is aligned to 8 or 16. [`Expr::Load`] and
    /// [`Expr::Store`] make one of the other.
    Vec(u8),
    /// [`Ty::Vec`] of `I32`; two are the place of a pixel.
    Ints(u8),
    /// The same of `Bool`, which lies in no memory.
    Bools(u8),
    /// Three or four columns, each a vector of as many parts.
    Mat(u8),
    Struct(StructId),
}

impl Ty {
    pub(crate) fn is_int(self) -> bool {
        matches!(self, Ty::I32 | Ty::U32)
    }

    /// A struct of the program, or one of velt/gpu that is the graphics card's own type there.
    pub(crate) fn has_fields(self) -> bool {
        matches!(
            self,
            Ty::Struct(_) | Ty::Vec(_) | Ty::Ints(_) | Ty::Bools(_) | Ty::Mat(_)
        )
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

/// What else a marked function takes that every helper names directly, as a [`Buffer`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Handle {
    /// An image of `F32` colours that is only read.
    Texture2d,
    /// An image of `F32` colours that is only written.
    Writable2d,
    /// Several of either, of one size.
    Texture2dArray,
    Writable2dArray,
    /// Six images of `F32` colours, read by a direction.
    Cube,
    /// An image of depths, an `F32` for each pixel, that is only read.
    Depth2d,
    /// The same with several for each pixel.
    DepthSamples2d,
    /// Several of one size.
    Depth2dArray,
    Sampler,
    /// One that compares.
    CompareSampler,
}

/// What is read of a texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextureOp {
    /// Of a place (`Vec(2)`; a direction, a `Vec(3)`, of a cube) and a level (`F32`), through a
    /// sampler: the colour, a `Vec(4)`.
    SampleLevel,
    /// Of a place, through a sampler, at the level that fits how it moves between neighbouring pixels
    /// ([`super::level`]): the colour.
    Sample,
    /// Of a pixel (`Ints(2)`) and a level (`I32`): its colour.
    Load,
    /// Of a level (`I32`), or of a texture that is written, which has one: the width and height, an
    /// `Ints(2)`.
    Size,
    /// Of depths, at a place (`Vec(2)`), a layer (`I32`) of an array, and a depth (`F32`), through a
    /// sampler: how much passes, an `F32`.
    Compare,
    /// Of a pixel (`Ints(2)`) and a level or a sample, both `I32`, with the layer of an array before
    /// it: the depth, an `F32`.
    LoadDepth,
    /// The number of layers of an array, an `I32`.
    Layers,
    /// The number of samples of a pixel, an `I32`.
    Samples,
}

/// What an array expression stands for: known where it is used, as arrays are only passed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Array {
    Buffer(Buffer),
    /// A table of the module.
    Const(ConstId),
    /// A small one the function makes, a variable of it ([`Var::len`]).
    Local(VarId),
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
    /// `[x, low, high]`, where `low` isn't known to be above `high`.
    Clamp,
    Mix,
    /// `[low, high, x]`.
    Smoothstep,
    Fract,
    /// `[edge, x]`.
    Step,
    Exp2,
    /// Of an `x` above 0.
    InverseSqrt,
    /// A half to the even number.
    RoundEven,
    /// Of a `U32`.
    ReverseBits,
    /// Of a vector, a `U32`, and the other way.
    Pack(Packed),
    Unpack(Packed),
    // On vectors only.
    Cross,
    Distance,
    Dot,
    /// Is each part of one that of the other? A `Bool`.
    Equal,
    /// Is a part of a mask, or each, true? A `Bool`.
    Any,
    All,
    Length,
    Normalize,
    Reflect,
    /// `[v, normal, eta]`, the last a number.
    Refract,
    /// Of a matrix.
    Transpose,
}

/// Numbers of a vector in one `U32`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Packed {
    /// Four from 0 to 1, or from -1 to 1.
    Unorm8,
    Snorm8,
    /// Two of these, or of 16 bits as they are.
    Unorm16,
    Snorm16,
    Float16,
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
    /// The part of a vector with this number, which it has.
    Nth(Box<[Expr; 2]>),
    /// An array with these elements, of this type: what a variable with a [`Var::len`] begins as.
    List(Ty, Vec<Expr>),
    /// [`Expr::Vec`] of `I32`s.
    Ints(u8, Vec<Expr>),
    /// The same of `Bool`s.
    Bools(u8, Vec<Expr>),
    /// What a texture gives, read through the sampler, if by one.
    Texture(TextureOp, Buffer, Option<Buffer>, Vec<Expr>),
    /// The matrix with these columns.
    Mat(u8, Vec<Expr>),
    /// A column of a matrix, by its place.
    Column(Box<Expr>, u8),
    /// The value of the type whose numbers lie in memory.
    Load(Ty, Box<Expr>),
    /// The numbers of a value of the type, for memory.
    Store(Ty, Box<Expr>),
    /// The numbers of a value of the type, written out: [`Expr::Store`] where nothing may be called.
    Held(Ty, Vec<Expr>),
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
            | Expr::Column(x, _)
            | Expr::Load(_, x)
            | Expr::Store(_, x)
            | Expr::Field(x, ..) => x.has_call(),
            Expr::Binary(_, a, b) => a.has_call() || b.has_call(),
            Expr::Select(xs) => xs.iter().any(Expr::has_call),
            Expr::Nth(xs) => xs.iter().any(Expr::has_call),
            Expr::Builtin(_, xs)
            | Expr::Make(_, xs)
            | Expr::Vec(_, xs)
            | Expr::List(_, xs)
            | Expr::Held(_, xs)
            | Expr::Ints(_, xs)
            | Expr::Bools(_, xs)
            | Expr::Texture(.., xs)
            | Expr::Mat(_, xs) => xs.iter().any(Expr::has_call),
            Expr::Call(..) => true,
        }
    }

    /// May it be written more than once: a name, a number, a part of a variable, or a vector of
    /// such?
    pub(crate) fn is_short(&self) -> bool {
        match self {
            Expr::Lit(_) | Expr::Const(_) | Expr::Var(_) => true,
            Expr::Part(x, ..) => matches!(**x, Expr::Var(_)),
            Expr::Vec(_, xs) | Expr::Ints(_, xs) | Expr::Bools(_, xs) => {
                xs.iter().all(Expr::is_short)
            }
            _ => false,
        }
    }

    /// Is it made of constants alone? The other side works such a one out while it makes the
    /// program, and refuses one that overflows.
    pub(crate) fn is_constant(&self) -> bool {
        match self {
            Expr::Lit(_) | Expr::Const(_) => true,
            Expr::Var(_) | Expr::Len(_) | Expr::Call(..) | Expr::Texture(..) => false,
            Expr::Elem(a, x) => matches!(a, Array::Const(_)) && x.is_constant(),
            Expr::Unary(_, x)
            | Expr::Convert(_, x)
            | Expr::Bits(_, x)
            | Expr::Part(x, ..)
            | Expr::Column(x, _)
            | Expr::Load(_, x)
            | Expr::Store(_, x)
            | Expr::Field(x, ..) => x.is_constant(),
            Expr::Binary(_, a, b) => a.is_constant() && b.is_constant(),
            Expr::Select(xs) => xs.iter().all(Expr::is_constant),
            Expr::Nth(xs) => xs.iter().all(Expr::is_constant),
            Expr::Builtin(_, xs)
            | Expr::Make(_, xs)
            | Expr::Vec(_, xs)
            | Expr::List(_, xs)
            | Expr::Held(_, xs)
            | Expr::Ints(_, xs)
            | Expr::Bools(_, xs)
            | Expr::Mat(_, xs) => xs.iter().all(Expr::is_constant),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Place {
    Var(VarId),
    Elem(Buffer, Expr),
    /// An element of an array the function made.
    Item(VarId, Expr),
}

impl Place {
    /// The value the place holds.
    pub(crate) fn read(&self) -> Expr {
        match self {
            Place::Var(v) => Expr::Var(*v),
            Place::Elem(b, i) => Expr::Elem(Array::Buffer(*b), Box::new(i.clone())),
            Place::Item(v, i) => Expr::Elem(Array::Local(*v), Box::new(i.clone())),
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
    /// The pixel at a place (`Ints(2)`) of a texture, and in a layer (`I32`) of an array of them, gets a
    /// colour (`Vec(4)`).
    StoreTexel(Buffer, Expr, Option<Expr>, Expr),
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
    /// The pixel gets no colour. It `leaves` the function, or goes on for those beside it.
    Discard {
        leaves: bool,
    },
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
    /// So many elements of `ty`: a small array, known only by its variable ([`Array::Local`]).
    pub len: Option<u32>,
}

/// A `struct` of the program with its type arguments put in.
#[derive(Clone, Debug)]
pub(crate) struct Struct {
    pub name: String,
    /// Their names in Velt and their types; never none.
    pub fields: Vec<(String, Ty)>,
    /// For each: does it lie there as its numbers ([`Program::in_struct`])?
    pub numbers: Vec<bool>,
    pub span: Span,
}

/// A constant of the module.
#[derive(Clone, Debug)]
pub(crate) struct Const {
    pub name: String,
    pub ty: Ty,
    /// One value, or a table's; none for a table of vectors, matrices or structs.
    pub values: Vec<Lit>,
    /// The elements of such a table, made of literals.
    pub made: Vec<Expr>,
    pub table: bool,
    pub span: Span,
}

impl Const {
    /// The number of elements of a table.
    pub(crate) fn len(&self) -> usize {
        self.values.len().max(self.made.len())
    }
}

/// A function with its type arguments and the arrays it is called with put in: its parameters are
/// the first `params` of its variables.
#[derive(Clone, Debug, Default)]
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
    /// The parameters that are no buffers and named as one.
    pub handles: FxHashMap<Buffer, Handle>,
    /// Each after those it holds.
    pub structs: Vec<Struct>,
    pub consts: Vec<Const>,
    pub funcs: Vec<Func>,
    /// Where velt/gpu declares its vectors and matrices.
    pub vectors: FxHashMap<Ty, Span>,
}

impl Program {
    /// The bytes of a `t` in memory, on both sides.
    fn size(&self, t: Ty) -> u32 {
        match t {
            Ty::F32 | Ty::I32 | Ty::U32 | Ty::Bool => 4,
            Ty::Vec(n) | Ty::Ints(n) | Ty::Bools(n) => 4 * u32::from(n),
            Ty::Mat(n) => 4 * u32::from(n) * u32::from(n),
            Ty::Struct(s) => {
                let fields = &self.structs[s.0].fields;
                fields.iter().map(|(_, t)| self.size(*t)).sum()
            }
        }
    }

    /// What the place of `t` in memory has to be a multiple of for the graphics card's own form of it,
    /// whose bytes are Velt's then: 8 or 16 for a vector, 16 for a matrix of four columns, and for a
    /// struct what one it holds so needs. `None` where that form has other bytes everywhere.
    fn align(&self, t: Ty) -> Option<u32> {
        match t {
            Ty::Vec(2) | Ty::Ints(2) => Some(8),
            Ty::Vec(_) | Ty::Ints(_) | Ty::Mat(4) => Some(16),
            // Its columns of three would lie at multiples of 16.
            Ty::Mat(_) => None,
            Ty::Struct(s) => {
                let s = &self.structs[s.0];
                let own = s.fields.iter().zip(&s.numbers).filter(|(_, n)| !**n);
                own.map(|((_, t), _)| self.align(*t).unwrap_or(4)).max()
            }
            _ => Some(4),
        }
    }

    /// Has `t` a form of its own for its numbers?
    pub(crate) fn has_numbers(&self, t: Ty) -> bool {
        match t {
            Ty::Vec(_) | Ty::Ints(_) | Ty::Mat(_) => true,
            Ty::Struct(_) => self.align(t).is_some_and(|a| a > 4),
            _ => false,
        }
    }

    /// Is `t` its numbers at `at` in what has `size` bytes, of which an array holds one behind the
    /// other?
    fn is_numbers(&self, t: Ty, at: u32, size: u32) -> bool {
        let fits = |a: u32| at.is_multiple_of(a) && size.is_multiple_of(a);
        self.has_numbers(t) && !self.align(t).is_some_and(fits)
    }

    /// Is an element of type `t` in a buffer its numbers? They lie one behind the other from 0.
    pub(crate) fn in_buffer(&self, t: Ty) -> bool {
        self.is_numbers(t, 0, self.size(t))
    }

    /// For each of `fields` of a struct: is it its numbers there?
    pub(crate) fn in_struct(&self, fields: &[(String, Ty)]) -> Vec<bool> {
        let size: u32 = fields.iter().map(|(_, t)| self.size(*t)).sum();
        let mut at = 0;
        let mut out = vec![];
        for (_, t) in fields {
            out.push(self.is_numbers(*t, at, size));
            at += self.size(*t);
        }
        out
    }
}

/// Something printed: a struct, a constant or a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Item {
    /// The numbers of a vector, a matrix or a struct that holds such, as they lie in memory.
    Memory(Ty),
    /// The function that makes the value of them, and the one that makes them of the value.
    Load(Ty),
    Store(Ty),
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
        | Expr::Column(x, _)
        | Expr::Load(_, x)
        | Expr::Store(_, x)
        | Expr::Field(x, ..) => visit_expr(x, v),
        Expr::Binary(_, a, b) => {
            visit_expr(a, v);
            visit_expr(b, v);
        }
        Expr::Select(xs) => xs.iter().for_each(|x| visit_expr(x, v)),
        Expr::Nth(xs) => xs.iter().for_each(|x| visit_expr(x, v)),
        Expr::Builtin(_, xs)
        | Expr::Make(_, xs)
        | Expr::Vec(_, xs)
        | Expr::List(_, xs)
        | Expr::Held(_, xs)
        | Expr::Ints(_, xs)
        | Expr::Bools(_, xs)
        | Expr::Texture(.., xs)
        | Expr::Mat(_, xs)
        | Expr::Call(_, xs) => xs.iter().for_each(|x| visit_expr(x, v)),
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
                if let Place::Elem(_, i) | Place::Item(_, i) = p {
                    visit_expr(i, v);
                }
                visit_expr(e, v);
            }
            StmtKind::StoreTexel(_, at, layer, color) => {
                visit_expr(at, v);
                layer.iter().for_each(|e| visit_expr(e, v));
                visit_expr(color, v);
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
            StmtKind::Break | StmtKind::Continue | StmtKind::Discard { .. } => {}
        }
    }
}
