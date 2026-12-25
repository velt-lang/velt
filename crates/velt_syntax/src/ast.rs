//! Surface AST produced by the parser.
//! CONTRACT FILE — maintainer-owned (see docs/internals/contracts/README.md).
//! Agents may not change existing items; request additions in an issue (see CONTRIBUTING.md).
//!
//! Every node carries a [`Span`]. Expressions and patterns also carry a [`NodeId`]
//! (unique per module) so later stages can keep side tables keyed by node.

use velt_common::Span;

mod blocks;
mod decls;
mod jsx;
mod num_array;
mod type_level;
mod type_parts;

pub use blocks::*;
pub use decls::*;
pub use jsx::*;
pub use num_array::*;
pub use type_level::*;
pub use type_parts::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

pub use crate::ast_names::{
    is_method_this, COMPUTED_KEY_FN, IMPORT_META, IMPORT_META_CLASS, IMPORT_META_FIELDS,
    IMPORT_META_MODULE, METHOD_THIS, NATIVE_CALL_FN, NATIVE_CALL_MODULE, OBJECT_GET_FN,
    OBJECT_SET_FN, SUPPRESSED_ERROR_CLASS, SUPPRESSED_ERROR_MODULE, SYMBOL_ASYNC_DISPOSE,
    SYMBOL_ASYNC_ITERATOR, SYMBOL_DISPOSE, SYMBOL_ITERATOR, TC39_NOT_SUPPORTED,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Ident {
    pub name: String,
    pub span: Span,
}

/// The first character of an ES private name (`#x`), kept in [`Ident::name`]: no identifier
/// can start with it, so `#x` and `x` are different members.
pub const PRIVATE_NAME_PREFIX: char = '#';

impl Ident {
    /// Is this an ES private name (`#x`)?
    pub fn is_private_name(&self) -> bool {
        self.name.starts_with(PRIVATE_NAME_PREFIX)
    }
}

#[derive(Clone, Debug)]
pub struct Module {
    pub items: Vec<Item>,
    pub span: Span,
    /// `// @jsxImportSource pkg` in the comments before the first token: the module whose
    /// `jsx-runtime` provides the JSX factories for this file.
    pub jsx_import_source: Option<String>,
    /// What JavaScript names the function literals that get a name: `function g() {}`, and from
    /// where they stand, `const f = () => {}`, `{ k: () => {} }`, `x = () => {}`, a default and
    /// a field. By the literal's span, sorted (see [`Module::fn_name`]). Additive.
    pub fn_names: Vec<(Span, String)>,
    /// A `.ts` or `.tsx` file: TypeScript's meaning where Velt's differs (what can be thrown). Additive.
    pub typescript: bool,
    /// The bindings of `catch` clauses that get the thrown value itself: `catch (e: any)` (true) and
    /// `catch (e: unknown)`, and `catch (e)` in TypeScript files, as `any`. By the pattern's span,
    /// sorted (see [`Module::value_catch`]). Additive.
    pub value_catches: Vec<(Span, bool)>,
}

impl Module {
    /// Does the `catch` binding at `span` get the thrown value itself: as `any` (true) or as
    /// `unknown`?
    pub fn value_catch(&self, span: Span) -> Option<bool> {
        let key = |s: &Span| (s.lo, s.hi);
        let at = (self.value_catches).partition_point(|(s, _)| key(s) < key(&span));
        let (s, any) = self.value_catches.get(at)?;
        (*s == span).then_some(*any)
    }
}

// ───────────────────────────── Items ─────────────────────────────

#[derive(Clone, Debug)]
pub struct Item {
    pub kind: ItemKind,
    /// `export` keyword present.
    pub exported: bool,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ItemKind {
    /// `import { a, b as c } from "velt/fs";`, `import * as ns from "./m";`. With `exported`
    /// set it is a re-export: `export { a, b as c } from "./m";`, `export * from "./m";`, or a
    /// local export list `export { a, b as c };` (empty `from`).
    Import(Import),
    Function(FnDecl),
    /// `struct Point { x: f64, y: f64; len(): f64 { ... } }` — value type.
    Struct(TypeDecl),
    /// `class User { name: string; constructor(...) {...} greet(): string {...} }` — heap owned.
    Class(TypeDecl),
    Interface(InterfaceDecl),
    Enum(EnumDecl),
    /// `type Id = u64;`
    TypeAlias(TypeAlias),
    /// Top-level `const X: T = expr;` / `let`.
    Var(VarDecl),
    /// `extend<T> Array<T> { methods }` — add methods to an existing type (used by std/prelude).
    Extend(ExtendDecl),
    /// `declare function name(a: i64): void;` — external C-ABI symbol (used by std for rt FFI);
    /// `declare c("lib") function f(...)` (`FnSig::c`) binds a C library's function;
    /// `@intrinsic declare function f(...)` declares a compiler intrinsic (sema knows the
    /// decorator by its hook role);
    /// `declare host("m") function f(...)` (`FnSig::host`) declares a function the JS host
    /// provides; `declare decorator function f(...)` (`FnSig::is_decorator`) declares a
    /// compile-time decorator.
    ExternFn(FnSig),
    /// `declare global { … }` / `declare module "spec" { … }`: declarations that augment the
    /// global scope or another module (TypeScript's augmentation; interfaces merge into the
    /// declaration of the same name).
    Augment(Augment),
    /// `namespace N { … }` / `declare namespace N { … }`: a scope of types (TypeScript's
    /// namespace without values). Its members are named `N.T` outside it; `namespace A.B { … }`
    /// is parsed as `A` holding the exported namespace `B`.
    Namespace(Namespace),
}

#[derive(Clone, Debug)]
pub struct Import {
    pub names: Vec<ImportName>,
    /// Module specifier string, e.g. `"std/fs"`, `"./util"`, `"some-pkg"`; empty for a local
    /// export list `export { a, b };`.
    pub from: String,
    pub from_span: Span,
    /// `import * as ns from "…"`: the namespace name (`names` is then empty).
    pub namespace: Option<Ident>,
    /// `export * from "…"`: re-export every export of the module (`names` is then empty).
    pub all: bool,
    /// `import x from "…"` (also `import x, { y } from` and `import x, * as ns from`): the
    /// default binding, given as the first of `names` (`default as x`, the `default` ident at
    /// `x`'s span), as `import { default as x }` would give it.
    pub default_import: bool,
    /// `import type * as ns from "…"`: only the module's types are used, so it isn't evaluated.
    /// (`import type { a }` and `import type x from` mark their names instead.)
    pub type_only: bool,
}

#[derive(Clone, Debug)]
pub struct ImportName {
    pub name: Ident,
    pub alias: Option<Ident>,
    /// `import type { T }` / `import { type T }`: usable in type positions only (erased).
    pub type_only: bool,
}

#[derive(Clone, Debug)]
pub struct GenericParam {
    pub name: Ident,
    /// `const T`: the literals a call passes for `T` are typed as written with `as const`.
    pub constant: bool,
    /// `T extends A & B`
    pub bounds: Vec<TypeExpr>,
    /// `T = Default` (used where a call, `new` or type annotation leaves `T` out).
    pub default: Option<TypeExpr>,
}

#[derive(Clone, Debug)]
pub struct Param {
    /// The parameter's name; for a destructured parameter (`pattern`), a name no source can
    /// spell (`#param0`, by position), which the function's body destructures.
    pub name: Ident,
    /// `[a, b]: T` / `{ a, b }: T`: a destructured parameter. The function's body starts by
    /// binding the pattern from the parameter, as `let [a, b] = #param0;` would (defaults inside
    /// the pattern included).
    pub pattern: Option<Pattern>,
    /// For an optional parameter, the written type plus `| null`.
    pub ty: TypeExpr,
    /// For an optional parameter, `null`.
    pub default: Option<Expr>,
    /// `@x name: T`: a Velt extension, for compile-time decorators only. Additive.
    pub decorators: Vec<Decorator>,
    /// `name?: T` — parsed as `name: T | null = null` (the flag only keeps the spelling).
    pub optional: bool,
    /// `...name: T[]` (the last parameter): a call's remaining arguments, spreads included,
    /// as one array. Parsed with the default `[]`.
    pub rest: bool,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct FnSig {
    pub name: Ident,
    pub generics: Vec<GenericParam>,
    pub params: Vec<Param>,
    /// `None` means `void`.
    pub ret: Option<TypeExpr>,
    /// `throws A | B` after the return type; `None`: the thrown types are inferred.
    pub throws: Option<TypeExpr>,
    pub is_async: bool,
    /// `unsafe function f()` / `unsafe m()`: calling it needs an `unsafe` block or function, and
    /// its body is one (docs/internals/design/c-ffi.md); `declare unsafe function`, allowed only
    /// on an `@intrinsic` declaration, likewise. Additive.
    pub is_unsafe: bool,
    /// `declare decorator function name(key: string): FieldDecorator;`: a compile-time decorator,
    /// data that is never called (https://github.com/velt-lang/velt/issues/2203). Always `false`
    /// for anything but a `declare` item. Additive.
    pub is_decorator: bool,
    /// The decorators written before the function or method (for overloads, on the
    /// implementation's signature). Additive.
    pub decorators: Vec<Decorator>,
    /// `declare generated("./gen") function f<T>(…): R;`: a function whose body a source
    /// generator writes per instance (docs/internals/design/source-generators.md). Parsed as a
    /// [`FnDecl`] with an empty body; `None` for every other function. Additive.
    pub generator: Option<GeneratorSpec>,
    /// `declare host("<module>") function name(…): R;`: a function the JS host provides, the
    /// WebAssembly import `<module>`.`name` (https://veltlang.com/docs/reference/host-functions/). `None` for every
    /// other function. Additive.
    pub host: Option<HostModule>,
    /// `declare c("<library>") function name(…): R;`: a function of a native library, called
    /// through the C ABI from `unsafe` code (docs/internals/design/c-ffi.md). `None` for every
    /// other function. Additive.
    pub c: Option<CLibrary>,
    /// `function*` / `*name()`: a generator (`yield` is allowed in its body).
    pub is_generator: bool,
    /// `function f(this: T, ...)`: the type of `this` in the body, when it is not `void` (a
    /// `this` parameter is no parameter: callers pass the receiver). `None` without one.
    pub this_param: Option<Box<TypeExpr>>,
    pub span: Span,
}

/// `@x`, `@ns.x`, `@x(args)`, `@ns.x(args)` or `@(expr)` before a declaration. Both kinds share
/// this node: name resolution decides whether it is a compile-time decorator (`x` names a
/// `declare decorator function`) or a TC39 run-time decorator (anything else).
#[derive(Clone, Debug)]
pub struct Decorator {
    /// What follows the `@`: an identifier or member chain, a call of one, or a parenthesized
    /// expression ([`ExprKind::Paren`]).
    pub expr: Expr,
    /// From the `@` to the end of `expr`.
    pub span: Span,
}

/// The generator module of a generated function: the specifier string of
/// `declare generated("<spec>") function`, resolved like an import of the declaring module.
#[derive(Clone, Debug)]
pub struct GeneratorSpec {
    pub spec: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct FnDecl {
    pub sig: FnSig,
    pub body: Block,
    /// TypeScript-form overloads: the bodiless signatures written right before this
    /// implementation (`function f(a: string): A;` `function f(a: number): B;` then
    /// `function f(a: string | number): A | B { ... }`), in order. Calls choose among them;
    /// the implementation's own signature is not callable from outside. Empty for a function
    /// without overloads, and always for function expressions, object-literal methods and
    /// constructors.
    pub overloads: Vec<FnSig>,
}

// ───────────────────────────── Types ─────────────────────────────

#[derive(Clone, Debug)]
pub struct TypeExpr {
    pub kind: TypeExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeExprKind {
    /// `i64`, `string`, `Map<string, i64>`, `fs.File` (path segments joined by '.').
    Named {
        path: Vec<Ident>,
        args: Vec<TypeExpr>,
    },
    /// `T[]`
    Array(Box<TypeExpr>),
    /// `[A, B]`, or `readonly [A, B]` (`readonly`, #4885: it matters to a tuple with an array
    /// rest, `readonly [A, ...B[]]`; any other tuple type means the same with and without it).
    Tuple {
        elems: Vec<TypeExpr>,
        readonly: bool,
    },
    /// `...T` in a tuple type (a variadic tuple type, `[string, ...A]`): `T`'s elements. Only
    /// a direct element of [`TypeExprKind::Tuple`].
    TupleRest(Box<TypeExpr>),
    /// `T?` / `name?: T` in a tuple type: an element that may be left out (`[A, B?]`). Only a
    /// direct element of [`TypeExprKind::Tuple`].
    TupleOptional(Box<TypeExpr>),
    /// `(a: A, b: B) => R`, optionally `=> R throws E` (the function may throw `E`).
    Function {
        params: Vec<TypeExpr>,
        ret: Box<TypeExpr>,
        throws: Option<Box<TypeExpr>>,
        /// `(a: A, ...xs: T[]) => R`: the last parameter is a rest parameter.
        rest: bool,
    },
    /// `<T>(x: T) => T`: a generic function type (`ty` is the function type).
    GenericFunction {
        type_params: Vec<GenericParam>,
        ty: Box<TypeExpr>,
    },
    /// `new (a: A) => R`: a construct signature, the type of a class used as a value (`ty`: the
    /// function type, generic or not, after `new`). `abstract new (a: A) => R` (`is_abstract`)
    /// also takes abstract classes, and cannot be called with `new`.
    Construct {
        ty: Box<TypeExpr>,
        is_abstract: bool,
    },
    /// `A | B` (a union type; `T | null` is an optional `T`).
    Union(Vec<TypeExpr>),
    /// `A & B` (an intersection; binds tighter than `|`). Generic bounds (`T extends A & B`)
    /// are [`GenericParam::bounds`] instead.
    Intersection(Vec<TypeExpr>),
    /// `T["k"]` (an indexed access type; the key is a string literal type or a union of them).
    Indexed {
        object: Box<TypeExpr>,
        key: Box<TypeExpr>,
    },
    /// Literal type: `"circle"`, `42`, `-1`, `1.5`, `true`.
    Literal(SignedLit),
    /// Object type `{ kind: "circle"; r: f64 }` (an anonymous object type).
    Object(Vec<ObjectTypeField>),
    /// An object type with an index signature: `{ [key: string]: T }`, possibly with named
    /// members (`{ name?: string; [key: string]: string | null }`). An interface whose body has
    /// an index signature is parsed as a type alias to one.
    IndexSig {
        /// The named members, in source order.
        fields: Vec<ObjectTypeField>,
        /// The key: `key: string` in `[key: string]`.
        key: Box<IndexKey>,
        /// The values' type.
        value: Box<TypeExpr>,
        /// `readonly [key: string]: T`
        readonly: bool,
    },
    /// An object type with call or construct signatures (`{ (x: T): R; n: number }`), as
    /// written; sema gives it TypeScript's type (`velt_sema::call_sigs`).
    Callable {
        sigs: Vec<CallSig>,
        /// The other members: an `Object` (empty when there are none) or an `IndexSig`.
        members: Box<TypeExpr>,
    },
    /// `typeof x`, `typeof ns.f`, `typeof obj.field` (a type query: the type of a value).
    /// `Query(vec![])` is the placeholder for a query the parser already reported (`typeof
    /// import("m")`, `typeof f<T>`); sema resolves it to the error type without a diagnostic.
    /// As the type of a class field, at the place of its initializer: the field is written
    /// without a type and has the one the initializer is checked to have (`x = f();`).
    Query(Vec<Ident>),
    /// `keyof T`: the union of `T`'s keys.
    KeyOf(Box<TypeExpr>),
    /// `C extends E ? T : F`: a conditional type (issue #934). `E` may hold `infer X`.
    Conditional(Box<ConditionalType>),
    /// `infer X` in the `extends` clause of a conditional type.
    Infer(Ident),
    /// `{ readonly [K in S as N]?: V }`: a mapped type (issue #934).
    Mapped(Box<MappedType>),
    /// `` `on${K}` ``: a template literal type; `quasis` has one more element than `types`.
    TemplateLiteral {
        quasis: Vec<String>,
        types: Vec<TypeExpr>,
    },
    /// `null` in type position.
    Null,
    /// `undefined` in type position (issue #930).
    Undefined,
    /// `void`
    Void,
    /// A type predicate as a return type (TypeScript's user-defined type guards):
    /// `x is T` (the function returns a `boolean` that is `true` when parameter `x` is a `T`),
    /// `this is T`, `asserts x is T` (the function returns only when `x` is a `T`) and
    /// `asserts x` (only when `x` is truthy; `ty: None`).
    Predicate {
        param: Box<Ident>,
        ty: Option<Box<TypeExpr>>,
        asserts: bool,
    },
    /// `weak T`: a weak reference to an object of type `T`, in the type of a field or a variable
    /// (`parent: weak Node | null`; docs/internals/design/cycles.md "`weak T`"). Sema checks
    /// where it may be written and what it may refer to.
    Weak(Box<TypeExpr>),
}

// ─────────────────────────── Statements ───────────────────────────

#[derive(Clone, Debug)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VarKind {
    Const,
    Let,
    /// `using x = e;`: a `const` whose value is disposed at the end of the enclosing block.
    Using,
    /// `await using x = e;`: `[Symbol.asyncDispose]()` is awaited at the end of the block.
    AwaitUsing,
}

impl VarKind {
    /// The declaration's keyword(s) as written: `const`, `let`, `using`, `await using`.
    pub fn keyword(self) -> &'static str {
        match self {
            VarKind::Const => "const",
            VarKind::Let => "let",
            VarKind::Using => "using",
            VarKind::AwaitUsing => "await using",
        }
    }
}

#[derive(Clone, Debug)]
pub struct VarDecl {
    pub kind: VarKind,
    pub pattern: Pattern,
    pub ty: Option<TypeExpr>,
    pub init: Option<Expr>,
    pub span: Span,
    /// `declare c const NAME: T;` (docs/internals/design/c-ffi.md): a constant whose value comes
    /// from the C headers of its package, per target. It has a type and no `init`.
    pub c_const: bool,
    /// `declare c("<library>") let name: T;` (or `const`, read-only; c-ffi.md "C variables"): a
    /// C library's variable, used in place from `unsafe` code. A type, no `init`. Additive.
    pub c_global: Option<CLibrary>,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum StmtKind {
    Var(VarDecl),
    Expr(Expr),
    Return(Option<Expr>),
    If {
        cond: Expr,
        then: Block,
        els: Option<Box<Stmt>>,
    },
    While {
        cond: Expr,
        body: Block,
    },
    DoWhile {
        body: Block,
        cond: Expr,
    },
    /// C-style `for (init; cond; update) body`.
    For {
        init: Option<Box<Stmt>>,
        cond: Option<Expr>,
        update: Option<Expr>,
        body: Block,
    },
    /// `for (const x of xs) body`, or `for await (const x of xs) body` (`is_await`).
    ForOf {
        kind: VarKind,
        pattern: Pattern,
        iter: Expr,
        body: Block,
        is_await: bool,
    },
    Break(Option<Ident>),
    Continue(Option<Ident>),
    Block(Block),
    /// `label: stmt`
    Labeled {
        label: Ident,
        body: Box<Stmt>,
    },
    Throw(Expr),
    /// `switch (discriminant) { case a: ...; default: ... }` (JS semantics: fallthrough, `break`).
    Switch {
        discriminant: Expr,
        cases: Vec<SwitchCase>,
    },
    Try {
        body: Block,
        catch: Option<(Option<Pattern>, Block)>,
        finally: Option<Block>,
    },
    /// `unsafe { … }`: a block whose code may call unsafe functions and do raw operations
    /// (docs/internals/design/c-ffi.md). Additive.
    Unsafe(Block),
    /// Nested function/struct/etc. declarations inside a block.
    Item(Box<Item>),
    Empty,
}

/// `case test: body` (`test: None` for `default:`).
#[derive(Clone, Debug)]
pub struct SwitchCase {
    pub test: Option<Expr>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

// ─────────────────────────── Expressions ──────────────────────────

#[derive(Clone, Debug)]
pub struct Expr {
    pub id: NodeId,
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    /// Integer literal with optional type suffix (`10u8`, `5i32`). Value fits u128.
    Int {
        value: u128,
        suffix: Option<String>,
    },
    Float {
        value: f64,
        suffix: Option<String>,
    },
    Str(String),
    Bool(bool),
    Null,
    /// `undefined` (issue #930): the nothing of a `T | undefined` type.
    Undefined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,    // -x
    Plus,   // +x
    Not,    // !x
    BitNot, // ~x
    TypeOf, // typeof x
    Delete, // delete r[k] (only on `Record`s; sema checks)
    Void,   // void x: evaluates x, the value is `undefined`
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    /// `==`: as `===` in typed code (no coercion), except that `== null` and `== undefined`
    /// match both nothings.
    Eq,
    /// `!=`
    NotEq,
    /// `===`
    StrictEq,
    /// `!==`
    StrictNotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    And,
    Or,
    Nullish, // && || ??
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    UShr,
    /// `k in o`. `#x in o`: the left operand is an `Ident` named `#x` (a private name; only the
    /// parser builds one, only here). Otherwise any expression (`"k" in o`, `KEY in o`,
    /// `Symbol.iterator in o`); in a `for` head before the first `;`, `in` outside parentheses
    /// is the loop's.
    In,
}

impl BinaryOp {
    /// `===` / `!==` as `==` / `!=` (the same operation unless one side is `null` or
    /// `undefined`); every other operator unchanged.
    pub fn loose(self) -> BinaryOp {
        match self {
            BinaryOp::StrictEq => BinaryOp::Eq,
            BinaryOp::StrictNotEq => BinaryOp::NotEq,
            op => op,
        }
    }

    /// `===` / `!==`.
    pub fn is_strict(self) -> bool {
        matches!(self, BinaryOp::StrictEq | BinaryOp::StrictNotEq)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateOp {
    Inc,
    Dec,
}

#[derive(Clone, Debug)]
pub enum ArrowBody {
    Expr(Box<Expr>),
    Block(Block),
}

#[derive(Clone, Debug)]
pub struct ArrowParam {
    /// The parameter's name; for a destructured parameter, a name no source can spell, as in
    /// [`Param::name`].
    pub name: Ident,
    /// `([k, v]) => …` / `({ a, b }: T) => …`: a destructured parameter (see [`Param::pattern`]).
    pub pattern: Option<Pattern>,
    /// Optional in arrows when inferable from context. For an optional parameter with a
    /// written type, that type plus `| null`.
    pub ty: Option<TypeExpr>,
    /// `(x: T = e) => …`: the value when a call leaves the argument out; `null` for an
    /// optional parameter.
    pub default: Option<Expr>,
    /// `(x?: T) => …`, parsed as `(x: T | null = null) => …` (the flag keeps the spelling).
    pub optional: bool,
    /// `(...xs: T[]) => …` (the last parameter): the remaining arguments as one array, as for
    /// [`Param::rest`].
    pub rest: bool,
}

#[derive(Clone, Debug)]
pub enum ObjectProp {
    /// `key: value`
    KeyValue(Ident, Expr),
    /// `{ key }`
    Shorthand(Ident),
    /// `{ ...other }`
    Spread(Expr),
    /// `{ name(params) { body } }`, `*[Symbol.iterator]() { ... }`: a method (its name in
    /// `sig.name`; generators and `async` as on class methods). Sema allows only
    /// `[Symbol.iterator]` / `[Symbol.asyncIterator]`, as the only member of the literal.
    Method(Box<FnDecl>),
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Lit(Lit),
    /// Template literal: `quasis.len() == exprs.len() + 1`. Quasis are already unescaped.
    Template {
        quasis: Vec<String>,
        exprs: Vec<Expr>,
    },
    Ident(Ident),
    This,
    /// `super` — only as `super(args)` in constructors or `super.method(args)`.
    Super,
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    /// `a = b` (op None) or compound `a += b` (op Some(Add)).
    Assign {
        op: Option<BinaryOp>,
        target: Box<Expr>,
        value: Box<Expr>,
    },
    /// `++x` / `x--`
    Update {
        op: UpdateOp,
        prefix: bool,
        target: Box<Expr>,
    },
    /// `cond ? a : b`
    Cond {
        cond: Box<Expr>,
        then: Box<Expr>,
        els: Box<Expr>,
    },
    /// `f(args)`; `optional` for `f?.(args)`.
    Call {
        callee: Box<Expr>,
        type_args: Vec<TypeExpr>,
        args: Vec<Expr>,
        optional: bool,
    },
    /// `new Foo<T>(args)`
    New {
        class: TypeExpr,
        args: Vec<Expr>,
    },
    /// `obj.prop` / `obj?.prop`; also `obj[Symbol.dispose]` (`prop` named [`SYMBOL_DISPOSE`]).
    Member {
        object: Box<Expr>,
        prop: Ident,
        optional: bool,
    },
    /// `obj[index]`, `obj[index, more…]` (an operator indexer with several keys,
    /// `m[Symbol.index](i, j)`). `optional` for `obj?.[index]`.
    Index {
        object: Box<Expr>,
        index: Box<Expr>,
        /// The keys after the first: `[j]` of `m[i, j]`; empty for `a[i]` (no allocation).
        more: Vec<Expr>,
        optional: bool,
    },
    Arrow {
        /// `<T>(x: T) => x`: type parameters (empty for an ordinary arrow).
        type_params: Vec<GenericParam>,
        params: Vec<ArrowParam>,
        ret: Option<TypeExpr>,
        /// `(x: T): R throws E => ...` (only after a return type).
        throws: Option<TypeExpr>,
        body: ArrowBody,
        is_async: bool,
    },
    /// `function* name(params): R { body }` (`async function*` too): a function expression.
    /// The name is optional (empty when left out). Only generators are allowed (sema); other
    /// functions are written as arrows.
    Function(Box<FnDecl>),
    /// `[a, b, ...c]` (spread elements are `Spread`).
    Array(Vec<Expr>),
    /// `[0x4, 0x13, -2, …]`: an [`ExprKind::Array`] of many number literals, packed (see
    /// [`NumArray`]). A leaf for passes that look for names, calls or closures; passes that take
    /// array literals apart see the `Array` it stands for through [`Expr::unpacked`]. Additive
    /// (#2421).
    NumArray(Box<NumArray>),
    /// `{ a: 1, b }` — anonymous struct literal, or struct literal when typed by context.
    Object(Vec<ObjectProp>),
    /// `Point { x: 1, y: 2 }` — explicitly named struct literal.
    StructLit {
        name: TypeExpr,
        props: Vec<ObjectProp>,
    },
    /// `...expr` inside array literals / call args.
    Spread(Box<Expr>),
    Await(Box<Expr>),
    /// `yield expr`, bare `yield` (`arg: None`) or `yield* iterable` (`delegate`).
    Yield {
        arg: Option<Box<Expr>>,
        delegate: bool,
    },
    /// `expr as T`
    Cast {
        expr: Box<Expr>,
        ty: TypeExpr,
    },
    /// `expr instanceof C` (`C` a class type).
    InstanceOf {
        expr: Box<Expr>,
        ty: TypeExpr,
    },
    Paren(Box<Expr>),
    /// `a, b, …` (two or more): the comma operator. `(a, b)` is a `Paren` around it, not a tuple.
    Comma(Vec<Expr>),
    /// `x!`: the value of `x`, which must not be `null` (checked: a `null` panics).
    NonNull(Box<Expr>),
    /// `unsafe { expr }` in expression position: `expr`, checked as code in an `unsafe` block
    /// (docs/internals/design/c-ffi.md). Additive.
    Unsafe(Box<Expr>),
    /// A JSX element or fragment: `<div class="a">{x}</div>`, `<></>`. Parentheses around an
    /// element are not kept (`(<a />)` is just the element).
    Jsx(Box<JsxElement>),
}

// ──────────────────────────── Patterns ────────────────────────────

#[derive(Clone, Debug)]
pub struct Pattern {
    pub id: NodeId,
    pub kind: PatternKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum PatternKind {
    /// Binding `x` (in `let`; mutability follows `let` vs `const`).
    Ident(Ident),
    /// `_`
    Wildcard,
    /// `{ a, b: renamed, ...rest }`
    Object {
        fields: Vec<(Ident, Pattern)>,
        rest: Option<Ident>,
    },
    /// `[a, b, ...rest]`
    Array {
        elems: Vec<Pattern>,
        rest: Option<Ident>,
    },
    /// `p = value` inside an object or array pattern (`{ a = 1 }`, `[x = 0]`): `value` when the
    /// field is `null` or the element is past the end (where JS reads `undefined`).
    Default {
        pattern: Box<Pattern>,
        value: Box<Expr>,
    },
}

/// A literal with an optional sign (`-1`, `-2.5`), as in literal types.
#[derive(Clone, Debug, PartialEq)]
pub struct SignedLit {
    pub lit: Lit,
    pub negative: bool,
}
