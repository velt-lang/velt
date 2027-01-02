//! Sema-side information about every definition (signatures, members, source AST, analysis
//! state). The final `hir::Def`s are built from these at the end of `check`.

use rustc_hash::FxHashMap;

use velt_common::Span;
use velt_syntax::ast;

use crate::hir::{self, AdtKind, DefId, PassMode, TyId};

/// Generic parameters of a definition: `TyKind::Param(i)` is `names[i]`.
#[derive(Clone, Default, Debug)]
pub(crate) struct Generics {
    pub names: Vec<String>,
    /// Interface bounds per parameter (`T extends A & B`).
    pub bounds: Vec<Vec<Bound>>,
    /// Per parameter, a function's default (`function f<T = string>()`, in terms of the
    /// parameters before it), used when nothing infers it; `None` without one. Empty when
    /// no parameter has one (a type's defaults live in `crate::type_defaults`).
    pub defaults: Vec<Option<TyId>>,
    /// Per parameter, a bound that is a type rather than an interface (`T extends Record<string,
    /// V>`, `T extends string | number`, `T extends readonly X[]`), in terms of the parameters:
    /// a type argument must be assignable to it (`crate::constraints`). Empty when no parameter
    /// has one.
    pub constraints: Vec<Option<TyId>>,
    /// Per parameter, whether it is a `const` one (`function f<const T>(x: T)`): up to the last
    /// that is, so empty when none is.
    pub consts: Vec<bool>,
}

impl Generics {
    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn push(&mut self, name: &str) {
        self.names.push(name.to_string());
        self.bounds.push(vec![]);
    }

    /// [`Self::push`] of the written parameter `p`.
    pub fn push_param(&mut self, p: &velt_syntax::ast::GenericParam) {
        self.push(&p.name.name);
        if p.constant {
            self.consts.resize(self.names.len() - 1, false);
            self.consts.push(true);
        }
    }
}

/// Ends the name of a type parameter sema adds that source can't name (the error type of a
/// function type in an `extend` target, `collect/ext_fn_errors.rs`): no identifier holds it, so
/// the name doesn't shadow a type in the scope, and messages show the name without it.
pub(crate) const HIDDEN_PARAM: char = '\'';

/// How messages show type parameter `name`: without the mark of a hidden one (`HIDDEN_PARAM`).
pub(crate) fn shown_param(name: &str) -> &str {
    name.strip_suffix(HIDDEN_PARAM).unwrap_or(name)
}

/// `T extends Iface<args>`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Bound {
    pub iface: DefId,
    pub args: Vec<TyId>,
}

#[derive(Clone, Debug)]
pub(crate) struct ParamSig {
    pub name: String,
    pub span: Span,
    pub ty: TyId,
    /// Current pass mode (non-Copy params start `Borrow` and may be inferred `BorrowMut` or
    /// `Owned`, see `crate::ownership`).
    pub mode: PassMode,
    /// Checked default value (inserted at call sites that omit the argument).
    pub default: Option<hir::Expr>,
}

/// The `this` parameter of a method.
#[derive(Clone, Debug)]
pub(crate) struct ThisSig {
    pub ty: TyId,
    pub mode: PassMode,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FnKind {
    Free,
    Method,
    Static,
    Ctor,
    /// Interface default method (`self_ty` is the implicit last generic param).
    IfaceDefault,
    Extern,
    Closure,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BodyState {
    Unchecked,
    InProgress,
    Done,
}

/// Where a function's result type comes from (https://veltlang.com/docs/reference/functions/ "Return types").
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RetSource {
    /// Written, implied (`void` without a `return` that has a value), or already inferred.
    Known,
    /// The `return` expressions of the body (`ret` is `Error` until the body is checked).
    Body,
    /// An unannotated `override`: the result of the method it overrides, with these type args.
    Base(DefId, Vec<TyId>),
}

/// A signature comparison that waits for an inferred result type: after the bodies are
/// checked, the result of `def` (substituted with `args`) must be `want` (`body::returns`).
#[derive(Clone)]
pub(crate) struct RetCheck {
    pub def: DefId,
    pub args: Vec<TyId>,
    pub want: RetWant,
    pub span: Span,
    pub message: String,
}

/// What a [`RetCheck`] compares with.
#[derive(Clone)]
pub(crate) enum RetWant {
    /// A known type (an interface method's result).
    Ty(TyId),
    /// The result of another function, substituted (the base method an override overrides).
    Of(DefId, Vec<TyId>),
    /// Nothing to compare: `def` is a synthesized method made before the result of this
    /// function was inferred, and takes it, substituted (`collect::short_overrides`).
    Given(DefId, Vec<TyId>),
    /// The same of one that calls the function in this field of its class
    /// (`collect::method_fields`).
    Field(usize, DefId, Vec<TyId>),
}

/// Where a function's body comes from.
#[derive(Clone, Copy, Debug)]
pub(crate) enum FnSource<'m> {
    Decl(&'m ast::FnDecl),
    Default(&'m ast::FnSig, &'m ast::Body),
}

/// Something inside a body that may throw (see `crate::throws`).
#[derive(Clone, Debug)]
pub(crate) enum ThrowSrc {
    /// `throw e`, or a call / `await` whose type says what it throws (a function value, a
    /// promise value).
    Direct(TyId, Span),
    /// A call of a function with these type args: its final `throws`, substituted.
    Call(DefId, Vec<TyId>, Span),
    /// A call of interface method `slot` of `iface<args>` (interface value or bounded generic).
    Slot {
        iface: DefId,
        slot: u32,
        args: Vec<TyId>,
        span: Span,
    },
    /// The field initializers of class `C<args>` run by a `new` or a constructor: what `C`'s
    /// own initializers throw (a base class's have a source of their own). Kept unexpanded
    /// until resolved ([`crate::throws`]), so classes whose initializers construct each other
    /// in a cycle get the whole cycle's errors whatever order they are checked in.
    Defaults(DefId, Vec<TyId>, Span),
    /// A call through a function value of this type: what is stored into the function types
    /// written without `throws` it may come from (`throws::fn_types`), beyond what the type
    /// says (that is a [`ThrowSrc::Direct`] of its own); with the site the value is read from,
    /// when known, only what is stored into that one.
    Indirect(TyId, Option<Span>, Span),
    /// The calls through `any` of a body (`throws::any_calls`): `any` in a program whose calls
    /// through `any` throw, nothing in one whose don't. Which one a program is, is known while
    /// its bodies are checked or after inference (`Ctx::any_calls_now`).
    AnyCall(Span),
    /// A call through a function value of this type, whatever the type says it throws: throws nothing
    /// by itself, and tells such a call from a `throw` (only with the switch of `throws::common`).
    Through(TyId, Span),
}

impl ThrowSrc {
    pub fn span(&self) -> Span {
        match self {
            ThrowSrc::AnyCall(s)
            | ThrowSrc::Direct(_, s)
            | ThrowSrc::Through(_, s)
            | ThrowSrc::Call(_, _, s)
            | ThrowSrc::Defaults(_, _, s)
            | ThrowSrc::Indirect(_, _, s)
            | ThrowSrc::Slot { span: s, .. } => *s,
        }
    }

    /// This source used at `span` (a field default evaluated by a `new` or a struct literal),
    /// with its types mapped by `f` (from the owner's generic context into the use).
    pub fn used_at(&self, span: Span, mut f: impl FnMut(TyId) -> TyId) -> ThrowSrc {
        match self {
            ThrowSrc::Direct(t, _) => ThrowSrc::Direct(f(*t), span),
            ThrowSrc::Through(t, _) => ThrowSrc::Through(f(*t), span),
            ThrowSrc::AnyCall(_) => ThrowSrc::AnyCall(span),
            ThrowSrc::Indirect(t, site, _) => ThrowSrc::Indirect(f(*t), *site, span),
            ThrowSrc::Call(d, args, _) => {
                ThrowSrc::Call(*d, args.iter().map(|&t| f(t)).collect(), span)
            }
            ThrowSrc::Defaults(d, args, _) => {
                ThrowSrc::Defaults(*d, args.iter().map(|&t| f(t)).collect(), span)
            }
            ThrowSrc::Slot {
                iface, slot, args, ..
            } => ThrowSrc::Slot {
                iface: *iface,
                slot: *slot,
                args: args.iter().map(|&t| f(t)).collect(),
                span,
            },
        }
    }
}

/// A written (or context-fixed) `throws` of a function: its bodies may throw only what `ty`
/// allows, and `ty` is the function's error type (ABI) even when the body throws less.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DeclaredThrows {
    /// `None`: must not throw (a closure where a non-throwing function type is expected).
    pub ty: Option<TyId>,
    pub span: Span,
    /// A closure without a written or expected error type: `ty` is what its body was known to
    /// throw where it was created (its function type needs one error type right away).
    pub from_body: bool,
    /// The clause as written, where `ty` allows more: what a call through a function value throws
    /// (`throws::common`). The body's own errors are checked against this.
    pub written: Option<TyId>,
    /// C calls the function: an error of a call through a function value ends the program there.
    pub by_c: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct FnInfo<'m> {
    /// Fully qualified name (see `hir::FnDef::name`).
    pub name: String,
    pub name_span: Span,
    pub span: Span,
    pub module: usize,
    pub kind: FnKind,
    pub generics: Generics,
    pub this: Option<ThisSig>,
    pub params: Vec<ParamSig>,
    pub ret: TyId,
    pub ret_span: Option<Span>,
    pub ret_source: RetSource,
    /// Pass modes are part of a dynamically dispatched ABI (vtable / interface / closure /
    /// extern): no ownership inference, moving out of params is an error.
    pub fixed_modes: bool,
    /// Where its body comes from: by units, std's resolved from std's unit when first read.
    pub source: crate::units::codec::lazy_source::LazySource<'m>,
    pub state: BodyState,
    /// Uncaught throw sources of the body (filled by the body pass).
    pub throw_srcs: Vec<ThrowSrc>,
    /// `throws` clause (or, for closures, the function type they were created for).
    pub declared_throws: Option<DeclaredThrows>,
    /// Final thrown type (filled by the throws pass).
    pub throws: Option<TyId>,
    /// Per-local role in the checked body (for the ownership passes).
    pub local_kinds: Vec<crate::body::LocalKind>,
    /// Owner type def for methods / ctors / defaults (class, struct, interface).
    pub owner: Option<DefId>,
    /// `declare async function` (M3 rt futures); other async functions are rejected in M2.
    pub is_async: bool,
    /// `declare host("m") function` (`hir::ExternFnDef::host`): the import and what crosses.
    pub host: Option<crate::hir::HostImport>,
    /// `declare c("lib") function` (`hir::ExternFnDef::c`). `None` for anything else.
    pub c: Option<crate::hir::CImport>,
    /// `@intrinsic declare function` (std/lang/intrinsics; `decorators::known`): what a call of
    /// it is. A call is
    /// checked against its signature and becomes the intrinsic (`body::expr::intrinsic_call`),
    /// so its `hir::ExternFnDef` is never called and lowering never declares its symbol.
    pub intrinsic: Option<crate::intrinsic_decls::DeclaredIntrinsic>,
    /// `@intrinsic declare unsafe function`: a call needs unsafe code, as an unsafe function's.
    pub unsafe_intrinsic: bool,
    /// Its declaration ends in a rest parameter (`...xs: T[]`), and is `unsafe`: read from the
    /// declaration once, so a caller needs no AST.
    pub rest: bool,
    pub sig_unsafe: bool,
    /// Its generator (`declare generated("./gen") function f<T>(): R`), from its declaration.
    pub generator: Option<velt_syntax::ast::GeneratorSpec>,
    /// A `declare` function's written signature (`crate::decorators` reads its decorators, and
    /// whether it declares one); `None` for every other function.
    pub extern_sig: Option<&'m ast::FnSig>,
    /// `function*` / `*name()`: a generator. `ret` is the declared result (`Generator<T>`,
    /// `Iterator<T>` or `Iterable<T>`, its `E` moved into `declared_throws`); a call returns it
    /// with the generator's final error type as `E` (`generators.rs`).
    pub is_generator: bool,
    /// `async function*` / `async *name()`: an async generator (`is_generator` is set too, and
    /// `is_async` is not: a call creates an `AsyncGenerator<T>`, not a promise). Its body may
    /// `await`; HIR `FnDef::is_async` is set for it.
    pub is_async_gen: bool,
    /// Arguments (spans of their places) moved into async calls: if the place is used again
    /// (or cannot be moved from), the argument becomes a clone (`crate::ownership::soft`).
    pub soft_moves: Vec<Span>,
    /// `private` method: only usable inside the body of `owner`.
    pub is_private: bool,
    /// `get name()`: read as a property (`x.name`), never called with `()`.
    pub is_getter: bool,
    /// std's inlining decorator, `@inline` or `@noInline`, with its span (set where decorators
    /// are checked, `decorators::known`; `body::inline_markers` checks `@inline`'s callees).
    pub inline_marker: Option<(crate::decorators::Inline, Span)>,
    /// Its `@variant`s: the functions its calls take when the arguments show it, the first that
    /// passes (`decorators::known::variant`, `body::expr::call`).
    pub variants: Vec<crate::decorators::Variant>,
    /// An override without a written result of a method returning `this`: it returns `this`
    /// too (TypeScript infers `this` from `return this;`; anything else is its TS2416).
    pub inherits_this: bool,
    /// Closures: stored or returned (captures by move), as opposed to passed directly.
    pub escaping: bool,
    /// Closures: the function values passed as parameters are always heap closures, so the
    /// body may keep them (a share). Set for the executor of `new Promise`, whose `resolve`
    /// and `reject` the prelude creates (https://veltlang.com/docs/reference/functions/ "Captures").
    pub keeps_fn_params: bool,
    /// Indices of params that are `Owned` only because the body reassigns them: a caller that
    /// uses the argument again passes a clone (`crate::ownership::mutation`).
    pub soft_params: Vec<usize>,
    /// Bit `i`: the body modifies what parameter `i` (`this` first) holds, whatever its mode
    /// (a method returning `this` it changes is `Owned`): a value read out of a `shared` cannot
    /// be the receiver of such a method (`crate::ownership::patch`).
    pub modified_params: u64,
    /// A closure's: bit `i`, the body changes what capture `i` holds (a captured object it
    /// writes or hands to a function that may change it), which changes the enclosing
    /// variable's object (`ownership::evidence`).
    pub modified_captures: u64,
    /// The bits of `modified_params` that hold whatever a function value given the parameter
    /// itself does: what the body or a known callee writes, or gives a function value a part of
    /// (`ownership::evidence`, `Evidence::written`). What function values write counts on its
    /// own (`ownership::exclusive::runs_code`).
    pub written_params: u64,
    /// As `written_params`, of `modified_captures`.
    pub written_captures: u64,
    /// The bits of `modified_params` the body is seen to write: an assignment, or a call of a
    /// function or method with this bit. Nothing a function value it doesn't know may do counts
    /// (`ownership::evidence`, `Evidence::known`).
    pub known_params: u64,
    /// As `known_params`, of `modified_captures`.
    pub known_captures: u64,
    /// Bit `i`: parameter `i` is a function value lent to the body (std's `@lent`): called only
    /// with values the body makes, never with its other arguments or what they hold, and never
    /// kept. The callback rule (`crate::ownership::patch`, `evidence`) passes it by at its
    /// calls, and a closure passed there does not escape (`ownership::kept_fns`).
    pub lent_fn_params: u64,
    /// Closures and generator function expressions: the captured variables the body modifies (name, first place). Allowed
    /// when the closure stays on its task, an error when it may reach a thread boundary
    /// (`crate::ownership::local_async`).
    pub mutated_captures: Vec<(String, Span)>,
    /// What it changes through the closures it captured (`ownership::local_async`).
    pub mutated_through: Vec<(String, Span)>,
    /// `mutated_captures` was not empty when the closure was checked (`changes_held`).
    pub assigns_capture: bool,
    /// Its declaration's result is written `this` ([`FnInfo::returns_this`], read without the
    /// declaration).
    pub ret_this: bool,
    /// What its body says to checks of other functions, for a function of a finished unit
    /// (`units::body_facts`, which answers for the others too).
    pub body_facts: Option<crate::units::body_facts::BodyFacts>,
}

impl<'m> FnInfo<'m> {
    /// Give the function its source, and with it what callers read of its declaration
    /// (`rest`, `sig_unsafe`, `generator`): the one place those are filled.
    pub(crate) fn set_source(&mut self, source: Option<FnSource<'m>>) {
        let sig = source.map(crate::body::defaults::fn_sig_ast);
        self.rest = sig.is_some_and(|s| s.params.last().is_some_and(|p| p.rest));
        self.sig_unsafe = sig.is_some_and(|s| s.is_unsafe);
        self.generator = match source {
            Some(FnSource::Decl(decl)) => decl.sig.generator.as_deref().cloned(),
            _ => None,
        };
        self.ret_this = matches!(source, Some(FnSource::Decl(d))
            if d.sig.ret.as_ref().is_some_and(is_this_type));
        self.source = crate::units::codec::lazy_source::LazySource::ready(source);
        self.body_facts = None;
    }
}

impl FnInfo<'_> {
    /// For a host or C function, per parameter whether the callee leaves it as it is: its other
    /// buffers (`u8[]`) and out-parameters are written, so their arguments are mutable borrows,
    /// and a buffer parameter takes views of bytes too
    /// (`body::expr::system_args`). `None` for every other function.
    pub fn buffer_params(&self) -> Option<Vec<bool>> {
        if let Some(h) = &self.host {
            let unwritten = |t: &crate::hir::HostTy| {
                !matches!(t, crate::hir::HostTy::Bytes { readonly: false })
            };
            return Some(h.params.iter().map(unwritten).collect());
        }
        if let Some(c) = &self.c {
            let unwritten = |t: &crate::hir::CTy| {
                !matches!(
                    t,
                    crate::hir::CTy::Buf { readonly: false } | crate::hir::CTy::Out
                )
            };
            return Some(c.params.iter().map(unwritten).collect());
        }
        None
    }

    /// Is this a host or C function ([`Self::buffer_params`])?
    pub fn has_buffer_params(&self) -> bool {
        self.host.is_some() || self.c.is_some()
    }

    /// Is this a function declared with a `this` parameter (`function f(this: T)`), whose
    /// `this` is a leading parameter that callers pass (`body::expr::this_param`)?
    pub fn has_this_param(&self) -> bool {
        matches!(self.kind, FnKind::Free | FnKind::Closure)
            && self.this.is_some()
            && self.source.get().is_some_and(|s| match s {
                FnSource::Decl(d) => d.sig.this_param.is_some(),
                _ => false,
            })
    }

    /// The type the polymorphic `this` type resolves to in this function: its class in an
    /// instance method.
    pub fn this_type(&self) -> Option<TyId> {
        match self.kind {
            FnKind::Method => self.this.as_ref().map(|t| t.ty),
            _ => None,
        }
    }

    /// Is the result the polymorphic `this` type (`m(): this`, or `inherits_this`)?
    pub fn returns_this(&self) -> bool {
        if self.inherits_this {
            return true;
        }
        self.kind == FnKind::Method && self.ret_this
    }
}

/// Is `t` the polymorphic `this` type?
pub(crate) fn is_this_type(t: &ast::TypeExpr) -> bool {
    matches!(&t.kind, ast::TypeExprKind::Named { path, args }
        if path.len() == 1 && path[0].name == "this" && args.is_empty())
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct MethodRef {
    pub def: DefId,
    pub is_static: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct FieldInfo {
    pub name: String,
    /// The type a read gives: `declared`, or `declared | null` for an optional field.
    pub ty: TyId,
    /// The written type, without the `null` a `?` adds (`Required` gives it back).
    pub declared: TyId,
    pub span: Span,
    pub readonly: bool,
    pub optional: bool,
    /// Has an initializer (`= e`, or optional → `null`).
    pub has_default: bool,
    pub default: Option<hir::Expr>,
    /// What evaluating `default` may throw, in the owner's generic context: a `new` or a struct
    /// literal that uses the default throws it too.
    pub default_throws: Vec<ThrowSrc>,
    /// `private`: the declaring type (inherited copies keep the base class).
    pub private_to: Option<DefId>,
    /// Declared `weak T | null` (`hir::FieldDef::weak`).
    pub weak: bool,
    /// An optional class field declared without being defined (`hir::FieldDef::declared_only`).
    pub declared_only: bool,
}

/// An initializer a class gives a field it inherits (`AdtInfo::redefined`).
#[derive(Clone, Debug)]
pub(crate) struct Redefined {
    /// The field (an index into `AdtInfo::fields`).
    pub field: usize,
    /// It runs right before the initializer of field `at`, one of the class's own
    /// (`fields.len()`: after the last).
    pub at: usize,
    /// The name the class declares it by.
    pub name: String,
    pub init: Option<hir::Expr>,
    /// What evaluating `init` may throw (as `FieldInfo::default_throws`).
    pub throws: Vec<ThrowSrc>,
}

#[derive(Clone, Debug)]
pub(crate) struct AdtInfo<'m> {
    pub name: String,
    pub qual_name: String,
    pub kind: AdtKind,
    pub module: usize,
    pub span: Span,
    pub generics: Generics,
    /// All fields; for classes the base class's fields come first.
    pub fields: Vec<FieldInfo>,
    pub own_fields_start: usize,
    /// Inherited fields this class gives an initializer of its own: an error class's
    /// `name = "AppError"` (the prelude `Error`'s `#name`). They run among the class's own
    /// initializers, in declaration order (hir `AdtDef::inherited_inits`).
    pub redefined: Vec<Redefined>,
    pub base: Option<TyId>,
    pub methods: FxHashMap<String, MethodRef>,
    /// Constructor: own, or inherited from the nearest base class that has one.
    pub ctor: Option<DefId>,
    pub own_ctor: Option<DefId>,
    pub vtable: Vec<DefId>,
    pub vslots: FxHashMap<String, u32>,
    pub implements: Vec<Bound>,
    /// Declares a `[Symbol.dispose]()` drop hook (such types are never Copy).
    pub has_dispose: bool,
    /// `static readonly` fields: one `Def::Global` each.
    pub statics: FxHashMap<String, DefId>,
    /// Declared `@cStruct` / `@cType` (its declaration's flags, read without it).
    pub c_struct: bool,
    pub c_type: bool,
    /// Its declaration: by units, std's resolved from std's unit when first read.
    pub decl: crate::units::codec::lazy_ast::LazyAst<'m, ast::TypeDecl>,
}

#[derive(Clone, Debug)]
pub(crate) struct VariantInfo {
    pub name: String,
    pub payload: Vec<TyId>,
    pub discriminant: i64,
    /// String enum member: its value (see `hir::VariantDef::str_value`).
    pub str_value: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct EnumInfo<'m> {
    pub name: String,
    pub qual_name: String,
    pub span: Span,
    pub generics: Generics,
    pub variants: Vec<VariantInfo>,
    /// Compiler-generated union type (`crate::unions`).
    pub is_union: bool,
    pub decl: Option<&'m ast::EnumDecl>,
}

/// Signature of an interface method (in terms of the interface's generics; the implementor
/// is `Param(generics.len())`).
#[derive(Clone, Debug)]
pub(crate) struct IfaceMethod {
    pub name: String,
    pub span: Span,
    pub params: Vec<ParamSig>,
    pub ret: TyId,
    /// A call may mutate the receiver: setters, else the join over the default and every
    /// implementation (inferred by `crate::ownership`).
    pub mut_this: bool,
    pub default: Option<DefId>,
    /// `get name()`: read as a property.
    pub is_getter: bool,
    /// The method's own type params (`m<U>(...)`): `Param(iface generics + 1 + k)`, after the
    /// implementor. Called on an interface value, through the slot's table of instantiations
    /// (#943).
    pub generics: Generics,
    /// `throws` clause: bounds what implementations may throw (else inferred from them).
    pub throws: Option<DeclaredThrows>,
    /// The last parameter is a rest parameter (`...xs: T[]`): a call packs the remaining
    /// arguments into its array.
    pub rest: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct IfaceInfo<'m> {
    pub name: String,
    pub qual_name: String,
    pub module: usize,
    pub span: Span,
    pub generics: Generics,
    /// Own fields followed by the inherited ones (`extends`, flattened).
    pub fields: Vec<FieldInfo>,
    /// Own methods followed by the inherited ones (`extends`, flattened); slot order.
    pub methods: Vec<IfaceMethod>,
    /// Direct `extends` interfaces (args in terms of this interface's generics).
    pub parents: Vec<Bound>,
    /// Its declaration: by units, std's resolved from std's unit when first read.
    pub decl: crate::units::codec::lazy_ast::LazyAst<'m, ast::InterfaceDecl>,
}

#[derive(Clone, Debug)]
pub(crate) struct GlobalInfo<'m> {
    pub name: String,
    pub qual_name: String,
    pub module: usize,
    pub span: Span,
    pub ty: TyId,
    pub init: Option<hir::Expr>,
    pub state: BodyState,
    pub src: GlobalSrc<'m>,
    /// A module-level `let` (module state, #76): a slot of the module state, not a constant.
    pub mutable: bool,
    /// Kept in the module state, evaluated once per process: a module-level `let`, or a `const`
    /// whose value is not a constant (`new Map()`, a call with effects) or whose identity shows
    /// (a function from a call, #802).
    pub stored: bool,
    /// A module-level `let` declared `weak T | null` (`hir::GlobalDef::weak`,
    /// body/weak_globals.rs), once its type is checked.
    pub weak: bool,
    /// `declare c const`: what it crosses as, once its type is checked.
    pub c_const: Option<crate::hir::CTy>,
    /// `declare c("<library>") let` (or `const`): the C variable, once its type is checked.
    pub c_global: Option<crate::hir::CGlobal>,
}

/// Source of a constant: a module-level `const`, or a `static readonly` field of a type.
#[derive(Clone, Debug)]
pub(crate) struct GlobalSrc<'m> {
    pub ann: Option<&'m ast::TypeExpr>,
    pub init: Option<&'m ast::Expr>,
    pub span: Span,
    /// Declaring type of a static field (its body may read it even when `private`).
    pub owner: Option<DefId>,
    pub is_private: bool,
    /// `declare c const`: no initializer, its value comes from C headers.
    pub c_const: bool,
    /// `declare c("<library>") let` (or `const`): no initializer, a C library defines it. With
    /// whether it is a `let`, which the program may assign.
    pub c_global: Option<(&'m ast::CLibrary, bool)>,
}

#[derive(Clone, Debug)]
pub(crate) enum DefInfo<'m> {
    Fn(Box<FnInfo<'m>>),
    Adt(Box<AdtInfo<'m>>),
    Enum(Box<EnumInfo<'m>>),
    Iface(Box<IfaceInfo<'m>>),
    Global(Box<GlobalInfo<'m>>),
}

/// A type alias `type X<T> = ...` (expanded where it is used).
#[derive(Clone, Debug)]
pub(crate) struct AliasInfo<'m> {
    pub module: usize,
    pub decl: &'m ast::TypeAlias,
    pub expanding: bool,
    /// Expanded at least once; an alias never used is checked on its own at the end
    /// ([`crate::resolve::check_unused_aliases`]).
    pub used: bool,
    /// Its C pointers' pointees were checked, once, at its declaration: an alias with no type
    /// arguments has the same expansion at every use (`Ctx::alias_written`, #3094).
    pub pointees_checked: bool,
    /// Declared in a generic function's body: that function's type parameters (and those of
    /// the functions and class around it), which the alias may name. They are its first
    /// parameters, before its own, and every use passes them on (`Ctx::item_type`).
    pub outer: Vec<String>,
}

/// An `extend<G> Target { methods }` block.
#[derive(Clone, Debug)]
pub(crate) struct Extension {
    pub generics: Generics,
    /// Target type pattern (uses `Param(0..generics)`).
    pub target: TyId,
    pub methods: FxHashMap<String, MethodRef>,
    /// `implements A, B`, each with the span of its entry (collect/ext_impls.rs).
    pub implements: Vec<(Bound, velt_common::Span)>,
}

/// The member name of method-table key `key` (`set #v` names `#v`).
pub(crate) fn key_member_name(key: &str) -> &str {
    key.strip_prefix("set ").unwrap_or(key)
}

/// Does method-table key `key` name an ES private member (`#m`, `get #v`, `set #v`)?
pub(crate) fn is_private_key(key: &str) -> bool {
    key_member_name(key).starts_with(velt_syntax::ast::PRIVATE_NAME_PREFIX)
}

/// Method-table key of a class / interface / `extend` member: its name, or `set <name>` for a
/// setter (`set name(v)`), which may share its name with a getter. The key is also the last
/// segment of the setter's def name (`Box.set size`) and how diagnostics name it.
pub(crate) fn member_key(name: &str, is_setter: bool) -> String {
    if is_setter {
        format!("set {name}")
    } else {
        name.to_string()
    }
}

/// Method-table key of a static method that shares its name with an instance method of the
/// same class (`Response.json(data)` and `res.json()`): the instance method keeps the plain key.
pub(crate) fn static_key(name: &str) -> String {
    format!("static {name}")
}

/// Is this method-table key a setter's (see [`member_key`])?
pub(crate) fn is_setter_key(key: &str) -> bool {
    key.starts_with("set ")
}
