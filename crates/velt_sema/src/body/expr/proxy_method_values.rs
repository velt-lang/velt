//! Can a program hold an array method under another name (#2424; `Program::array_methods_open`)?
//! An array method's algorithm (velt/lang/proxy/array) is compiled only for the names the program
//! calls through `any`. That is enough while a method read from a proxy or an array is only ever
//! reached by its own name. An `ArrayMethod` value comes from one kind of operation: a read through
//! `any` or `Reflect.get` whose key names the method. So the names called cover what can run unless
//! the program's own code
//!
//! - reads a member through `any` or `Reflect.get` by a computed key, or by the literal key `get`
//!   (one naming an array method can give that method alone, which counts as called);
//! - holds `Array.prototype` as a value (`velt_syntax::array_prototype_reads`), but for a member
//!   read from a cast of it by its name, which counts the same;
//! - calls a member `get` through `any`, which may be `Reflect.get` held as a value;
//! - reads a property descriptor, whose `value` is such a read;
//! - makes a proxy whose handler isn't an object literal written directly as the second argument of
//!   `new Proxy(...)`, or whose literal has an `ownKeys` member, a computed key or a spread. Std
//!   reads the keys such a trap lists (`Object.values`, `entries`, a spread) with its own key, so a
//!   program can choose them; without one, std reads only the real own keys of a target, whose
//!   values are what the program stored there.
//!
//! The one exception is a forwarding `get` trap in such a literal: nothing else can reach it, so it
//! runs only with the key that was read, which the rules above account for. In a `get` that doesn't
//! use `this`, and whose key parameter has no default, `Reflect.get(t, k, ...)` and `t[k]` don't
//! count, with `t` and `k` its first two parameters, if nothing assigns either name
//! (`body::assigned`: destructuring targets, closures and their defaults included, and a
//! parameter `param_copies` renamed because the trap assigns it).
//!
//! Any other program has every algorithm compiled.

use std::collections::BTreeSet;

use rustc_hash::FxHashSet;
use velt_common::Span;
use velt_syntax::ast;

use super::literal_this::takes_this;
use crate::body::assigned::{assigned_in_expr, assigned_in_stmt, pattern_defaults, Assigned};
use crate::body::frame::Frame;
use crate::body::FnCx;
use crate::ctx::{Ctx, Item};

/// The methods a proxy of an array runs generically (std/lang/proxy/array_names.velt).
pub(crate) const ARRAY_METHODS: [&str; 18] = [
    "push",
    "pop",
    "shift",
    "unshift",
    "splice",
    "map",
    "filter",
    "forEach",
    "some",
    "every",
    "find",
    "includes",
    "indexOf",
    "lastIndexOf",
    "join",
    "slice",
    "reverse",
    "sort",
];

/// What sema saw while checking bodies.
#[derive(Clone, Default)]
pub(crate) struct MethodFacts {
    /// The program's reads by a computed key.
    reads: Vec<Span>,
    /// The ones a forwarding trap makes with its own key.
    forwards: FxHashSet<Span>,
    /// One of its reads has the literal key `get`, or it can read a method in another way above.
    named: bool,
    /// It names `Array.prototype`.
    array_prototype: bool,
    /// The literal keys of its reads (lazy_std `literal_method.rs`).
    pub(crate) read_names: BTreeSet<String>,
    /// The `get` members of handlers written directly in `new Proxy(...)`.
    traps: FxHashSet<Span>,
    /// The literal names its own code calls through `any` (`Program::any_call_names`).
    pub(crate) call_names: BTreeSet<String>,
    /// Its own code spreads or destructures an `any` (std's hooks call `next()` through `any`
    /// on its behalf: `throws::any_calls::generator_throws`).
    pub(crate) any_iterated: bool,
    /// The literal keys of the calls through `any` its own code makes, as lowering notes them
    /// for glue (`instantiation_cycles::any_growth`).
    pub(crate) glue_keys: BTreeSet<String>,
    /// One of those calls has a key that is not a literal (`o[k]()` with `k` computed): glue
    /// may call any member.
    pub(crate) computed_glue: bool,
    /// Those of `call_names` of a call with an argument that may run code, and those of these whose
    /// member its own code writes, in a function or an argument and elsewhere (`crate::read_first`).
    pub(crate) call_first: BTreeSet<String>,
    pub(crate) written: BTreeSet<String>,
    pub(crate) written_outside: BTreeSet<String>,
}

impl MethodFacts {
    /// What stands `inside` a body that is checked again: its new check notes its own.
    pub(crate) fn forget(&mut self, inside: impl Fn(&Span) -> bool) {
        self.reads.retain(|s| !inside(s));
        self.forwards.retain(|s| !inside(s));
        self.traps.retain(|s| !inside(s));
    }
}

impl MethodFacts {
    /// Does the program read a member through a computed key (`o[k]`, `o[k]()`)?
    pub(crate) fn computed_calls(&self) -> bool {
        !self.reads.is_empty()
    }
}

impl FnCx<'_, '_> {
    fn in_user_module(&self) -> bool {
        !self.cx.scopes[self.module].is_std
    }

    /// A read through `any` with the literal key `name`, in the program's own code.
    pub(crate) fn note_named_read(&mut self, name: &str) {
        if !self.in_user_module() {
            return;
        }
        self.cx.method_facts.named |= name == "get";
        if !self.cx.method_facts.read_names.contains(name) {
            self.cx.method_facts.read_names.insert(name.to_string());
        }
    }

    /// A read through `any` by a computed key, at `span`.
    pub(crate) fn note_computed_read(&mut self, span: Span) {
        if self.in_user_module() {
            self.cx.method_facts.reads.push(span);
        }
    }

    /// The read at `span` of `target[key]`: a forwarding read, when they are the first two
    /// parameters of the trap being checked (`note_computed_read` counts the read itself).
    pub(crate) fn note_forward_key(&mut self, target: &ast::Expr, key: &ast::Expr, span: Span) {
        let Some((t, k)) = self.f.trap_key else {
            return;
        };
        if self.names_param(target, t) && self.names_param(key, k) {
            self.f.forward_reads.push(span);
        }
    }

    /// The read at `span` of `target[key]`, as `note_forward_key` with a checked `target`.
    pub(crate) fn note_index_forward(
        &mut self,
        target: &crate::hir::Expr,
        key: &ast::Expr,
        span: Span,
    ) {
        let (Some((t, k)), crate::hir::ExprKind::Local(l, ..)) = (self.f.trap_key, &target.kind)
        else {
            return;
        };
        if self.f.locals[l.0 as usize].span == t && self.names_param(key, k) {
            self.f.forward_reads.push(span);
        }
    }

    fn names_param(&self, e: &ast::Expr, param: Span) -> bool {
        let ast::ExprKind::Ident(id) = &e.kind else {
            return false;
        };
        let local = self.declared_local(&id.name);
        local.is_some_and(|l| self.f.locals[l.0 as usize].span == param)
    }

    /// `Reflect.get(args)` at `span`.
    pub(crate) fn note_reflect_get(&mut self, args: &[ast::Expr], span: Span) {
        let spread = args
            .iter()
            .any(|a| matches!(a.kind, ast::ExprKind::Spread(_)));
        match args.get(1).map(|k| &k.kind) {
            Some(ast::ExprKind::Lit(ast::Lit::Str(k))) if !spread => self.note_named_read(k),
            _ => {
                self.note_computed_read(span);
                if let (Some(t), Some(k), false) = (args.first(), args.get(1), spread) {
                    self.note_forward_key(t, k, span);
                }
            }
        }
    }

    /// The program's own code names `Array.prototype` ([`finish`]).
    pub(crate) fn note_array_prototype(&mut self) {
        self.cx.method_facts.array_prototype |= self.in_user_module();
    }

    /// A property descriptor is read: its `value` is a read of that key.
    pub(crate) fn note_descriptor_read(&mut self) {
        if self.in_user_module() {
            self.cx.method_facts.named = true;
        }
    }

    /// `new class(args)`: a handler written directly in `new Proxy(...)` has its `get` noted.
    pub(crate) fn note_direct_handler(&mut self, class: &ast::TypeExpr, args: &[ast::Expr]) {
        let ast::TypeExprKind::Named { path, .. } = &class.kind else {
            return;
        };
        if !self.in_user_module() || path.len() != 1 || path[0].name != "Proxy" {
            return;
        }
        let proxy = self.cx.prelude_adt("Proxy");
        if !matches!(self.lookup_type_path(path), Some(Item::Def(d)) if Some(d) == proxy) {
            return;
        }
        let Some(ast::ExprKind::Object(props)) = args.get(1).map(|h| &h.kind) else {
            self.cx.method_facts.named = true;
            return;
        };
        for p in props {
            match p {
                // `[K]: ...` may be `ownKeys`, under a name not known here.
                ast::ObjectProp::KeyValue(name, _)
                    if name.name == "ownKeys" || name.name.starts_with('[') =>
                {
                    self.cx.method_facts.named = true;
                }
                ast::ObjectProp::KeyValue(name, value) => {
                    if name.name == "get" && matches!(value.kind, ast::ExprKind::Arrow { .. }) {
                        self.cx.method_facts.traps.insert(value.span);
                    }
                }
                ast::ObjectProp::Shorthand(name) => {
                    self.cx.method_facts.named |= name.name == "ownKeys";
                }
                ast::ObjectProp::Spread(_) => self.cx.method_facts.named = true,
                ast::ObjectProp::Method(m) => {
                    self.cx.method_facts.named |= m.sig.name.name == "ownKeys";
                }
            }
        }
    }

    /// A class made through a value (`new P(...)`), which may be `Proxy` with any handler.
    pub(crate) fn note_new_through_value(&mut self) {
        if self.in_user_module() {
            self.cx.method_facts.named = true;
        }
    }

    /// The closure `e` is being checked: the spans of its target and key parameters when it is a
    /// `get` trap that can only be called with the key that was read (module docs).
    pub(crate) fn trap_key_of(&self, e: &ast::Expr) -> Option<(Span, Span)> {
        let ast::ExprKind::Arrow { params, body, .. } = &e.kind else {
            return None;
        };
        if !self.cx.method_facts.traps.contains(&e.span) || takes_this(e) {
            return None;
        }
        let (t, k) = (params.first()?, params.get(1)?);
        for p in [t, k] {
            if p.pattern.is_some() || p.default.is_some() || p.optional || p.rest {
                return None;
            }
            // A parameter the trap assigns was renamed and copied into a local of its name, with
            // its span (`param_copies`): the reads by that name are the copy's, which an
            // assignment may have changed, so they don't forward the key that was read.
            if p.name.name.starts_with(crate::param_copies::PREFIX) {
                return None;
            }
        }
        let mut written = Assigned::default();
        let mut defaults: Vec<&ast::Expr> =
            params.iter().filter_map(|p| p.default.as_deref()).collect();
        for p in params.iter().filter_map(|p| p.pattern.as_ref()) {
            pattern_defaults(p, &mut defaults);
        }
        for d in defaults {
            assigned_in_expr(d, &mut written);
        }
        match body {
            ast::ArrowBody::Expr(b) => assigned_in_expr(b, &mut written),
            ast::ArrowBody::Block(b) => {
                for s in &b.stmts {
                    assigned_in_stmt(s, &mut written);
                }
            }
        }
        let free = |p: &ast::ArrowParam| !written.contains_key(p.name.name.as_str());
        (free(t) && free(k)).then_some((t.name.span, k.name.span))
    }

    /// The closure with `frame` has been checked: its forwarding reads count.
    pub(crate) fn finish_trap(&mut self, frame: &Frame) {
        self.cx
            .method_facts
            .forwards
            .extend(frame.forward_reads.iter().copied());
    }
}

/// `Program::array_methods_open` and `Program::any_call_names`.
pub(crate) fn finish(cx: &mut Ctx) -> (bool, Vec<String>) {
    let mut names = std::mem::take(&mut cx.method_facts.call_names);
    if !cx.loads_adt("Proxy") {
        return (false, names.into_iter().collect());
    }
    let f = &cx.method_facts;
    let mut open =
        f.named || names.contains("get") || f.reads.iter().any(|r| !f.forwards.contains(r));
    let mut read: Vec<String> = f.read_names.iter().cloned().collect();
    if f.array_prototype && !open {
        for m in cx.modules.iter().filter(|m| !m.is_std) {
            let from = velt_syntax::array_prototype_reads(&m.ast);
            open |= from.any;
            read.extend(from.names);
        }
    }
    names.extend((read.into_iter()).filter(|n| ARRAY_METHODS.contains(&n.as_str())));
    (open, names.into_iter().collect())
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    MethodFacts {
        reads, forwards, named, array_prototype, read_names, traps, call_names, any_iterated, glue_keys,
        computed_glue, call_first, written, written_outside,
    }
}
