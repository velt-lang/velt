//! What a class's `toJSON` throws, `JSON.stringify` throws (std/lang/hooks/json_fault.velt), as a
//! fault that a `catch` of the function calling it takes (`std_hooks::text_faults`). The function
//! throws it too, so that a caller's `catch` takes it as in JavaScript (#6534): it counts as what a
//! proxy's trap throws (`proxy_field_errors.rs`), under the same conditions, so that it is never a
//! compile error (`throws::proxy_fields`).
//!
//! So does what a `toJSON` throws that an object has as a member of its own (#5873), as `any`: the
//! object may come from anywhere, so which function it is isn't known. Counted in a program whose
//! code gives an object such a member that may throw ([`OwnCode`]). And what a getter of an object
//! literal throws, which `JSON.stringify` reads (one of a class is no own member, so it isn't
//! read).

use velt_common::Span;
use velt_syntax::{ast, visit};

use crate::body::FnCx;
use crate::defs::{DefInfo, FnSource, ThrowSrc};
use crate::hir::{self, AdtKind, DefId, TyId, TyKind};
use crate::hooks::TO_JSON;
use crate::object_copies::holds_by;

/// May the body throw, by what is written: a `throw`, a call, a `new`, and with `reads` a member
/// read, which may run a getter that throws?
#[derive(Default)]
struct MayThrow {
    may: bool,
    reads: bool,
}

impl MayThrow {
    fn block(body: &ast::Block, reads: bool) -> bool {
        let mut may = MayThrow { may: false, reads };
        visit::walk_block(body, &mut may);
        may.may
    }

    fn expr(e: &ast::Expr, reads: bool) -> bool {
        let mut may = MayThrow { may: false, reads };
        visit::walk_expr(e, &mut may);
        may.may
    }
}

impl<'a> visit::Visit<'a> for MayThrow {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        self.may |= matches!(s.kind, ast::StmtKind::Throw(..));
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        self.may |= match &e.kind {
            ast::ExprKind::Call { .. } | ast::ExprKind::New { .. } => true,
            ast::ExprKind::Member { .. } | ast::ExprKind::Index { .. } => self.reads,
            _ => false,
        };
    }
}

/// The bits of `object_copies.trap_proxies` for [`FnCx::find_json_code`]'s answers, over those of
/// the traps (`proxy_field_errors`): an own `toJSON` that may throw, a getter of an object that
/// may, and one of an object or a class.
const OWN_JSON_THROWS: u16 = 1 << 14;
const OWN_GETTER_THROWS: u16 = 1 << 13;
const GETTER_THROWS: u16 = 1 << 12;
/// A setter of an object or a class may throw.
const SETTER_THROWS: u16 = 1 << 11;

/// The names of the program's getters that may throw, for the reads that may run one
/// (`throws::any_reads`).
#[derive(Clone, Default)]
pub(crate) struct ThrowingGetters {
    names: rustc_hash::FxHashSet<String>,
    /// One has a name known only at run time, or no plain one (a symbol's).
    unnamed: bool,
}

impl ThrowingGetters {
    fn add(&mut self, name: Option<&str>) {
        let plain = |n: &&str| {
            !n.is_empty()
                && n.chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '$')
        };
        match name.filter(plain) {
            Some(n) => drop(self.names.insert(n.to_string())),
            None => self.unnamed = true,
        }
    }

    /// May a read of `key` run one?
    pub(crate) fn may_run(&self, key: Key) -> bool {
        self.unnamed
            || match key {
                Key::Named(n) => self.names.contains(n),
                Key::Number => (self.names.iter()).any(|n| n.starts_with(|c: char| c.is_numeric())),
                Key::Unknown => !self.names.is_empty(),
            }
    }
}

/// The key of a read through `any`.
#[derive(Clone, Copy)]
pub(crate) enum Key<'k> {
    Named(&'k str),
    Number,
    Unknown,
}

impl<'k> Key<'k> {
    /// The key `k` of a read, `None` for one not at hand.
    pub(crate) fn of(k: Option<&'k hir::Expr>) -> Key<'k> {
        match k.map(|k| &k.kind) {
            Some(hir::ExprKind::Lit(hir::Lit::Str(name))) => Key::Named(name),
            _ => Key::Unknown,
        }
    }
}

/// What the code gives objects that `JSON.stringify` runs and that may throw, as the bits above: a
/// member `toJSON` of an object's own (in an object literal, as a class's field, by an assignment,
/// or under the text `"toJSON"`), and a getter (in an object literal, or by
/// `Object.defineProperty`).
struct OwnCode {
    found: u16,
    /// The getters behind [`GETTER_THROWS`].
    getters: ThrowingGetters,
    /// A member read may throw too: there is a getter that throws (found by a first walk).
    reads: bool,
}

impl OwnCode {
    fn note(&mut self, bits: u16, throws: bool) {
        self.found |= u16::from(throws) * bits;
    }

    /// A getter `name` (`None`: known only at run time), of an object itself or (`own` false) of a
    /// class.
    fn getter(&mut self, name: Option<&str>, own: bool, throws: bool) {
        if throws {
            self.found |= GETTER_THROWS | if own { OWN_GETTER_THROWS } else { 0 };
            self.getters.add(name);
        }
    }

    /// The member is `value`: what a function written there may throw, by [`MayThrow`]. Any other
    /// value but a literal may be a function from elsewhere.
    fn value(&self, value: &ast::Expr) -> bool {
        match &value.kind {
            ast::ExprKind::Lit(_) => false,
            ast::ExprKind::Paren(x) => self.value(x),
            ast::ExprKind::Arrow { .. } | ast::ExprKind::Function(_) => {
                MayThrow::expr(value, self.reads)
            }
            _ => true,
        }
    }

    /// May the function that `p` gives member `name` throw? `None` for another member.
    fn member(&self, p: &ast::ObjectProp, name: &str) -> Option<bool> {
        match p {
            ast::ObjectProp::KeyValue(k, v) => (k.name == name).then(|| self.value(v)),
            ast::ObjectProp::Shorthand(k) => (k.name == name).then_some(true),
            ast::ObjectProp::Method(f) => {
                (f.sig.name.name == name).then(|| MayThrow::block(&f.body, self.reads))
            }
            ast::ObjectProp::Spread(_) => None,
        }
    }
}

/// The function of `get k() { … }` in an object literal, whose value the parser gives.
fn getter_fn(value: &ast::Expr) -> Option<&ast::Expr> {
    accessor_fn(value, ast::OBJECT_GET_FN)
}

/// The function of the accessor in an object literal that the parser writes as a call of `named`.
fn accessor_fn<'e>(value: &'e ast::Expr, named: &str) -> Option<&'e ast::Expr> {
    let ast::ExprKind::Call { callee, args, .. } = &value.kind else {
        return None;
    };
    let is = matches!(&callee.kind, ast::ExprKind::Ident(f) if f.name == named);
    args.first().filter(|_| is)
}

/// The `get` functions of the property descriptors in an argument of `Object.defineProperty`, with
/// the name the call gives the property.
struct Descriptors<'c, 'n>(&'c mut OwnCode, Option<&'n str>);

impl<'a> visit::Visit<'a> for Descriptors<'_, '_> {
    fn expr(&mut self, e: &'a ast::Expr) {
        if let ast::ExprKind::Object(props) = &e.kind {
            let throws = props.iter().any(|p| self.0.member(p, "get") == Some(true));
            self.0.getter(self.1, true, throws);
            let throws = props.iter().any(|p| self.0.member(p, "set") == Some(true));
            self.0.note(SETTER_THROWS, throws);
        }
    }
}

impl<'a> visit::Visit<'a> for OwnCode {
    fn item(&mut self, item: &'a ast::Item) {
        if let ast::ItemKind::Class(c) = &item.kind {
            for f in c.fields.iter().filter(|f| f.name.name == TO_JSON) {
                let throws = f.default.as_ref().is_none_or(|v| self.value(v));
                self.note(OWN_JSON_THROWS, throws);
            }
            for m in c.methods.iter().filter(|m| m.is_getter) {
                let throws = MayThrow::block(&m.decl.body, self.reads);
                self.getter(Some(&m.decl.sig.name.name), false, throws);
            }
            for m in c.methods.iter().filter(|m| m.is_setter) {
                self.note(SETTER_THROWS, MayThrow::block(&m.decl.body, self.reads));
            }
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            ast::ExprKind::Lit(ast::Lit::Str(s)) => self.note(OWN_JSON_THROWS, s == TO_JSON),
            ast::ExprKind::Assign { target, value, .. } => {
                if let ast::ExprKind::Member { prop, .. } = &target.kind {
                    if prop.name == TO_JSON {
                        self.note(OWN_JSON_THROWS, self.value(value));
                    }
                }
            }
            ast::ExprKind::Object(props) => {
                for p in props {
                    match p {
                        ast::ObjectProp::KeyValue(k, v) => {
                            if let Some(f) = getter_fn(v) {
                                self.getter(Some(&k.name), true, self.value(f));
                            }
                        }
                        // `get [k]() { … }`: `...computedKey(k, objectGet(() => { … }))`.
                        ast::ObjectProp::Spread(x) => {
                            if let ast::ExprKind::Call { args, .. } = &x.kind {
                                if let Some(f) = args.iter().find_map(getter_fn) {
                                    self.getter(None, true, self.value(f));
                                }
                            }
                        }
                        _ => {}
                    }
                    if let ast::ObjectProp::KeyValue(_, v) = p {
                        let setter = accessor_fn(v, ast::OBJECT_SET_FN);
                        self.note(SETTER_THROWS, setter.is_some_and(|f| self.value(f)));
                    }
                    self.note(OWN_JSON_THROWS, self.member(p, TO_JSON) == Some(true));
                }
            }
            ast::ExprKind::Call { callee, args, .. } => {
                if let ast::ExprKind::Member { prop, .. } = &callee.kind {
                    if matches!(prop.name.as_str(), "defineProperty" | "defineProperties") {
                        let name = match args.get(1).map(|a| &a.kind) {
                            Some(ast::ExprKind::Lit(ast::Lit::Str(s))) => Some(s.as_str()),
                            _ => None,
                        };
                        for a in args {
                            visit::walk_expr(a, &mut Descriptors(self, name));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

impl FnCx<'_, '_> {
    /// Has the program a getter, of an object or a class, that may throw and that a read of `key` may
    /// run?
    pub(crate) fn program_getter_throws(&mut self, key: Key) -> bool {
        self.program_facts() & GETTER_THROWS != 0 && self.cx.throwing_getters.may_run(key)
    }

    /// Has the program an accessor of that kind that may throw? A typed value that is a view of an
    /// object with accessors runs them.
    pub(super) fn program_accessor_throws(&mut self, write: bool) -> bool {
        self.program_facts() & if write { SETTER_THROWS } else { GETTER_THROWS } != 0
    }

    /// What [`OwnCode`] finds, looked for once per check with the program's traps
    /// ([`Self::program_facts`]).
    pub(super) fn find_json_code(&mut self) -> u16 {
        let walk = |reads: bool| {
            let mut find = OwnCode {
                found: 0,
                getters: Default::default(),
                reads,
            };
            for m in self.cx.modules.iter().filter(|m| !m.is_std) {
                visit::walk_module(&m.ast, &mut find);
            }
            find
        };
        let found = match walk(false) {
            find if find.found & GETTER_THROWS != 0 => walk(true),
            find => find,
        };
        self.cx.throwing_getters = found.getters;
        found.found
    }

    /// A call at `span` that writes a value of `targs`' type as JSON, outside a `try` with a
    /// `catch` in its function: the body throws what a `toJSON` of the program's classes throws,
    /// where the value may hold an object with one.
    pub(super) fn json_method_src(&mut self, targs: &[TyId], span: Span) {
        if !self.proxy_errors_count() {
            return;
        }
        let own = self.program_facts() & (OWN_JSON_THROWS | OWN_GETTER_THROWS);
        if own != 0 && (targs.first()).is_none_or(|&t| self.may_run_own(t, own)) {
            if let Some(any) = self.any_ty() {
                self.cx.fn_sites.proxy_fields = true;
                self.proxy_field_spans.insert(span);
                self.throw_src(ThrowSrc::Direct(any, span));
                return;
            }
        }
        let methods = self.throwing_to_json();
        if methods.is_empty() || !(targs.first()).is_none_or(|&t| self.may_hold_instance(t)) {
            return;
        }
        self.cx.fn_sites.proxy_fields = true;
        self.proxy_field_spans.insert(span);
        for m in methods {
            // What one of a generic class throws doesn't say which instance it is of.
            let n = self.cx.fn_info(m).generics.len();
            let any = self.any_ty().unwrap_or(self.cx.ty.error);
            self.throw_src(ThrowSrc::Call(m, vec![any; n], span));
        }
    }

    /// The `toJSON` methods of the program's own classes that may throw. Every call of
    /// `JSON.stringify` asks, so only the definitions made since the last one are looked at.
    fn throwing_to_json(&mut self) -> Vec<DefId> {
        let reads = self.program_facts() & GETTER_THROWS != 0;
        let (seen, mut found) = std::mem::take(&mut self.cx.throwing_to_json);
        let end = self.cx.info.len();
        // (A check by units: the app's definitions follow std's.)
        let from = seen.max(self.cx.unit_base as usize);
        for i in from..end {
            let Some(m) = self.own_to_json(i) else {
                continue;
            };
            let f = self.cx.fn_info(m);
            let Some(FnSource::Decl(d)) = f.source.get().filter(|_| !f.is_async) else {
                continue;
            };
            let body = crate::body::driver::decl_body(self.cx.modules[f.module], d);
            if MayThrow::block(body, reads) {
                found.push(m);
            }
        }
        self.cx.throwing_to_json = (end.max(seen), found.clone());
        found
    }

    /// The `toJSON` method that definition `i`, a class of the program's own, declares.
    fn own_to_json(&self, i: usize) -> Option<DefId> {
        let DefInfo::Adt(a) = &self.cx.info[i] else {
            return None;
        };
        if a.kind != AdtKind::Class || self.cx.scopes[a.module].is_std {
            return None;
        }
        let m = a.methods.get(TO_JSON)?;
        let own = self.cx.fn_info(m.def).owner == Some(DefId(i as u32));
        (own && !m.is_static).then_some(m.def)
    }

    /// May a value of type `t` hold an instance of a class: is one, a dynamic value, an interface's
    /// or a type parameter's among what it holds?
    fn may_hold_instance(&mut self, t: TyId) -> bool {
        let mut is = |cx: &mut crate::ctx::Ctx, x: TyId| {
            cx.class_of(x).is_some() || matches!(cx.ty.kind(x), TyKind::Dyn(..) | TyKind::Param(_))
        };
        holds_by(self.cx, t, &mut is, &mut rustc_hash::FxHashSet::default())
    }

    /// May a value of type `t` hold an object that has what `own` says (an own `toJSON`, a
    /// getter): is one of its type, a function (a record's), or what [`Self::may_hold_instance`]
    /// looks for, among what it holds?
    fn may_run_own(&mut self, t: TyId, own: u16) -> bool {
        let mut is = |cx: &mut crate::ctx::Ctx, x: TyId| match cx.ty.kind(x) {
            TyKind::Dyn(..) | TyKind::Param(_) | TyKind::FnPtr { .. } => true,
            TyKind::Adt(d, _) => {
                let has = |a: &crate::defs::AdtInfo| {
                    a.kind == AdtKind::Anon && own & OWN_GETTER_THROWS != 0
                        || a.fields.iter().any(|f| f.name == TO_JSON)
                };
                cx.adt(*d).is_some_and(has) || cx.class_of(x).is_some()
            }
            _ => cx.class_of(x).is_some(),
        };
        holds_by(self.cx, t, &mut is, &mut rustc_hash::FxHashSet::default())
    }
}
