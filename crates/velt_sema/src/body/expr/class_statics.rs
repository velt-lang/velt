//! The static members of a class used as a plain value (#5478, `ctor_objects.rs`): `k.make(1)`,
//! `k.count` and `k.count = 2` of a `k: any` that holds a class. The class's object keeps a
//! function written here, which a member read, call or write through `any` asks
//! (std/lang/hooks/class_statics.velt, velt_vir `lower/class_statics.rs`):
//!
//! ```text
//! (key, op, v) =>
//!   op === 3 ? "count\0" :                         // the names of its own static fields
//!   key === "make" ? (op === 1 ? true : op === 2 ? false : C.make) :
//!   key === "count" ? (op === 1 ? true : op === 2 ? written(C.count = v) : C.count) :
//!   key === "\0members" ? "0\0m\0make\0" :           // std's questions
//!   key === "\0inherited" ? "size\0" :
//!   op === 0 ? undefined : false
//! ```
//!
//! `op` 0 reads, 1 asks whether the class has the member, 2 writes it. The two keys no program
//! writes are std's (std/lang/hooks/class_statics.velt, class_own.velt), only read: how many
//! arguments the constructor takes with the names of its own methods and accessors, which are not
//! enumerable, and the names of its base classes' static fields, which `for…in` visits (#7414). The class itself stays
//! the one place of each value. A base class's statics are the class's own members too, as in
//! JavaScript, but not among its own names: read and called on the class itself, which is the
//! `this` of the method. A write of a base class's field would give the class one of its own,
//! which it has no room for, and is refused, as `C.name = v` is. One that can't be an `any` (a
//! generic method) or that only the class may name (`private`) stops the program where it is asked
//! for.
//!
//! An inherited method that uses `this` is a copy for the subclass (`collect::static_this`), which
//! may have errors of its own (`this.made++` of a base class's field). Its call here is no use of
//! the copy by the program (`FnCx::asks_static`): such a copy stops the program where it is called
//! (`stop_unused_copies`).

use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp, ExprKind as E};

use super::ctor_objects::{arrow_param, ident_expr};
use super::setters::synth;
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{AdtKind, DefId, TyId};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The parameter `key` of the function above: no name the program can write, so code that sees it
/// is the function's own.
const KEY: &str = "#key";

/// The keys std reads the names by (std/lang/hooks/keys.velt `CLASS_MEMBERS`, `CLASS_INHERITED`).
const MEMBERS: &str = "\0members";
const INHERITED: &str = "\0inherited";

/// A static member of a class, as its object answers for it.
struct Static {
    name: String,
    /// A field: written and listed too.
    field: bool,
    /// What the list of the methods says it is (std/lang/hooks/class_own.velt): `m`, or `g`, `s`
    /// and `b` for a getter, a setter and both.
    kind: char,
    /// Of the class itself, not of a base class.
    own: bool,
    /// The class itself, by its name in its module: a method's `this`, also of one a base class
    /// declares.
    class: String,
    /// The class that declares it, for messages.
    of: String,
    /// A method's parameters: whether each is a rest parameter.
    params: Vec<bool>,
    /// How its value is read.
    read: Read,
    /// A field that an `any` can be written to (not a `readonly` one).
    written: bool,
}

/// How a static member's value is an `any`.
#[derive(Clone, Copy, PartialEq)]
enum Read {
    /// `C.name`.
    Value,
    /// `(a, b) => C.name(a, b)`: a method that uses `this`, which has no value of its own.
    Called,
    /// Not yet.
    Refused,
}

impl FnCx<'_, '_> {
    /// The function that answers for the static members of class `d` (module docs), checked in the
    /// class's module; `None` for a class without any (unless `always`), or of std's.
    pub(super) fn class_statics(
        &mut self,
        d: DefId,
        always: bool,
        span: Span,
    ) -> Option<ast::Expr> {
        let module = self.cx.adt(d)?.module;
        if self.cx.scopes[module].is_std {
            return None;
        }
        let mut members = self.static_members(d);
        if members.is_empty() && !always {
            return None;
        }
        if !self.cx.has_static_table(d) {
            members.iter_mut().for_each(|m| m.read = Read::Refused);
        }
        let hooks_module = velt_common::std_module!(lang_hooks_class_statics);
        self.cx.demand_std(hooks_module);
        let any = self.any_ty()?;
        for m in members.iter_mut().filter(|m| m.read != Read::Refused) {
            if self.static_converts(&static_read(m, span), module, any) {
                let write = static_write(m, some_any(span), span);
                m.written = m.field && self.static_converts(&write, module, any);
                continue;
            }
            m.read = Read::Called;
            if m.field || !self.static_converts(&static_read(m, span), module, any) {
                m.read = Read::Refused;
            }
        }
        Some(answer(&members, self.constructor_length(d), span))
    }

    /// Has the object of class `d` a function that answers for its static members (`class_statics`)?
    /// Its module is asked for then.
    pub(super) fn answers_statics(&mut self, d: DefId, always: bool) -> bool {
        let std = |m: usize| self.cx.scopes[m].is_std;
        let own = self.cx.adt(d).is_some_and(|a| !std(a.module));
        let has = own && (always || !self.static_members(d).is_empty());
        if has {
            let hooks_module = velt_common::std_module!(lang_hooks_class_statics);
            self.cx.demand_std(hooks_module);
        }
        has
    }

    /// Does `e`, in `module`, give a value that `any` holds? Checked and undone.
    fn static_converts(&mut self, e: &ast::Expr, module: usize, any: TyId) -> bool {
        let diags = self.cx.diags.len();
        let mark = crate::body::recheck::Mark::here(self.cx);
        let mut fcx = crate::body::driver::detached(self.cx, module, &[]);
        // As in the function that answers, whose parameter it is (`asks_static`).
        let key = ast::Ident {
            name: KEY.into(),
            span: e.span,
        };
        let string = fcx.cx.ty.str_;
        fcx.declare_local(&key, string, LocalKind::Const);
        let h = fcx.expr(e, Some(any), Want::Move);
        let converts = fcx.try_coerce(h, any).is_ok();
        let ok = converts && !mark.own_failed(self.cx);
        mark.rollback(self.cx);
        self.cx.diags.truncate(diags);
        ok
    }

    /// Is the code being checked the function that answers for a class's static members?
    pub(super) fn asks_static(&self) -> bool {
        self.is_local_name(KEY)
    }

    /// `C.length`: how many parameters the constructor of class `d` has before the first with a
    /// default or `...`; none for the one JavaScript gives a class without its own.
    fn constructor_length(&self, d: DefId) -> usize {
        let decl = self.cx.adt(d).and_then(|a| a.decl.get());
        let ctor = decl.and_then(|t| t.constructor.as_ref());
        ctor.map_or(0, |c| {
            let counted = c
                .sig
                .params
                .iter()
                .take_while(|p| !p.rest && (p.optional || p.default.is_none()));
            counted.count()
        })
    }

    /// Has a class of the program a static field of a base class, which `for…in` of the class lists?
    /// Asked for each loop, so each class is looked at once.
    pub(in crate::body) fn inherits_static_fields(&mut self) -> bool {
        let Some(classes) = self.cx.static_heirs_to_ask() else {
            return true;
        };
        if classes.is_empty() {
            return false;
        }
        let heir = |d: DefId| {
            self.cx.adt(d).is_some_and(|a| a.base.is_some())
                && self.static_members(d).iter().any(inherited_field)
        };
        let found = classes.into_iter().any(heir);
        self.cx.note_static_heirs(found);
        found
    }

    /// The public and private static members of class `d` and of the program's classes it extends.
    fn static_members(&self, d: DefId) -> Vec<Static> {
        let mut out: Vec<Static> = vec![];
        let class = self.cx.adt(d).map_or(String::new(), |a| a.name.clone());
        let mut at = Some(d);
        while let Some(c) = at {
            let program = |a: &&crate::defs::AdtInfo<'_>| {
                a.kind == AdtKind::Class && !self.cx.scopes[a.module].is_std
            };
            let Some(a) = self.cx.adt(c).filter(program) else {
                break;
            };
            let base = a.base;
            let of = a.name.clone();
            if let Some(t) = a.decl.get() {
                let fields = (t.fields.iter().filter(|f| f.is_static))
                    .map(|f| (f.name.name.clone(), None, !f.is_private, 'm'));
                // A generic method's type arguments would all be `any` here.
                let methods = (t.methods.iter()).filter(|m| m.is_static).map(|m| {
                    let sig = &m.decl.sig;
                    let params: Vec<bool> = sig.params.iter().map(|p| p.rest).collect();
                    let plain = sig.generics.is_empty();
                    let kind = match (m.is_getter, m.is_setter) {
                        (true, _) => 'g',
                        (_, true) => 's',
                        _ => 'm',
                    };
                    let public = !m.is_private && plain;
                    (sig.name.name.clone(), Some(params), public, kind)
                });
                for (name, params, public, kind) in fields.chain(methods) {
                    let hidden = name.starts_with(ast::PRIVATE_NAME_PREFIX)
                        || name.starts_with('<')
                        || name.starts_with('[');
                    if hidden {
                        continue;
                    }
                    if let Some(m) = out.iter_mut().find(|m| m.name == name) {
                        // The other half of an accessor.
                        if m.of == of && m.kind != kind && m.kind != 'm' {
                            m.kind = 'b';
                        }
                        continue;
                    }
                    out.push(Static {
                        name,
                        field: params.is_none(),
                        kind,
                        params: params.unwrap_or_default(),
                        own: c == d,
                        class: class.clone(),
                        of: of.clone(),
                        read: match public && !class.contains('.') {
                            true => Read::Value,
                            false => Read::Refused,
                        },
                        written: false,
                    });
                }
            }
            at = base.and_then(|b| self.cx.class_of(b)).map(|(b, _)| b);
        }
        out
    }
}

/// Is `m` a static field of a base class that `for…in` of the class visits? Every function has its
/// own `name` and `length`, which hide such a field's name there.
fn inherited_field(m: &Static) -> bool {
    m.field && !m.own && rank(&m.name) == 2
}

/// Where JavaScript lists a class's own static `name`: `length` and `name` are there before the
/// others are defined.
fn rank(name: &str) -> usize {
    match name {
        "length" => 0,
        "name" => 1,
        _ => 2,
    }
}

/// The function for `members` (module docs), of a class whose constructor takes `length` arguments.
fn answer(members: &[Static], length: usize, span: Span) -> ast::Expr {
    let e = |kind| synth(kind, span);
    let bool_lit = |b| e(E::Lit(ast::Lit::Bool(b)));
    let text = |s: &str| e(E::Lit(ast::Lit::Str(s.to_string())));
    let is_op = |n: u128| {
        let n = ast::Lit::Int {
            value: velt_common::U128::new(n),
            suffix: None,
        };
        equal(ident_expr("op", span), e(E::Lit(n)), span)
    };
    let mut out = cond(
        is_op(0),
        e(E::Lit(ast::Lit::Undefined)),
        bool_lit(false),
        span,
    );
    let mut listed = format!("{length}\0");
    for m in members.iter().filter(|m| m.own && !m.field) {
        let kind = match (m.kind, m.read) {
            // A method an `any` can't give (`Read::Refused`).
            ('m', Read::Refused) => 'r',
            (kind, _) => kind,
        };
        listed += &format!("{kind}\0{}\0", m.name);
    }
    let names = |of: Vec<&Static>| -> String {
        let each = of.into_iter().map(|m| format!("{}\0", m.name));
        each.collect()
    };
    let inherited = names(members.iter().filter(|m| inherited_field(m)).collect());
    for (key, names) in [(INHERITED, inherited), (MEMBERS, listed)] {
        if !names.is_empty() {
            let hit = equal(ident_expr(KEY, span), text(key), span);
            out = cond(hit, text(&names), out, span);
        }
    }
    for m in members.iter().rev() {
        let what = format!("{}.{}", m.of, m.name);
        let refused = || hooks::class_static_refused(ty::Str::of(text(&what))).ast(span);
        let read = match m.read {
            Read::Refused => refused(),
            _ => static_read(m, span),
        };
        let write = match m.written {
            true => {
                let set = static_write(m, ident_expr("v", span), span);
                hooks::class_static_written(ty::Any::of(set)).ast(span)
            }
            false => bool_lit(false),
        };
        let ops = cond(
            is_op(1),
            bool_lit(true),
            cond(is_op(2), write, read, span),
            span,
        );
        let hit = equal(ident_expr(KEY, span), text(&m.name), span);
        out = cond(hit, ops, out, span);
    }
    let mut own: Vec<&Static> = members.iter().filter(|m| m.own && m.field).collect();
    own.sort_by_key(|m| rank(&m.name));
    let names = names(own);
    // One text: an array would make every `string[]` of the program one that an `any` may hold.
    let body = cond(is_op(3), text(&names), out, span);
    let params = [(KEY, "string"), ("op", "number"), ("v", "any")]
        .into_iter()
        .map(|(name, t)| ast::ArrowParam {
            ty: Some(Box::new(named(t, span))),
            ..arrow_param(name, false, span)
        })
        .collect();
    arrow(params, Some(named("any", span)), body, span)
}

/// The value of `m` (`Read`).
fn static_read(m: &Static, span: Span) -> ast::Expr {
    let member = synth(
        E::Member {
            object: Box::new(ident_expr(&m.class, span)),
            prop: ast::Ident {
                name: m.name.clone(),
                span,
            },
            optional: false,
        },
        span,
    );
    if m.read != Read::Called {
        return member;
    }
    let arg = |k: usize| format!("#a{k}");
    let (mut params, mut args) = (vec![], vec![]);
    for (k, &rest) in m.params.iter().enumerate() {
        let any = named("any", span);
        let ty = match rest {
            true => ast::TypeExpr {
                kind: ast::TypeExprKind::Array(Box::new(any)),
                span,
            },
            false => any,
        };
        params.push(ast::ArrowParam {
            ty: Some(Box::new(ty)),
            ..arrow_param(&arg(k), rest, span)
        });
        let a = ident_expr(&arg(k), span);
        args.push(match rest {
            true => synth(E::Spread(Box::new(a)), span),
            false => a,
        });
    }
    let call = synth(
        E::Call {
            callee: Box::new(member),
            type_args: vec![],
            args,
            optional: false,
        },
        span,
    );
    arrow(params, None, call, span)
}

/// `C.name = v`.
fn static_write(m: &Static, v: ast::Expr, span: Span) -> ast::Expr {
    synth(
        E::Assign {
            op: None,
            target: Box::new(static_read(m, span)),
            value: Box::new(v),
        },
        span,
    )
}

/// `false as any`: some `any`, for a check of what takes one. (Of an `undefined` that check would count
/// as one the program puts in any slot, `FnCx::note_nothing_slot`: every class might be a proxy then.)
fn some_any(span: Span) -> ast::Expr {
    synth(
        E::Cast {
            expr: Box::new(synth(E::Lit(ast::Lit::Bool(false)), span)),
            ty: Box::new(named("any", span)),
        },
        span,
    )
}

fn arrow(
    params: Vec<ast::ArrowParam>,
    ret: Option<ast::TypeExpr>,
    body: ast::Expr,
    span: Span,
) -> ast::Expr {
    synth(
        E::Arrow {
            type_params: vec![].into(),
            params: params.into(),
            ret: ret.map(Box::new),
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(body)),
            is_async: false,
        },
        span,
    )
}

fn equal(lhs: ast::Expr, rhs: ast::Expr, span: Span) -> ast::Expr {
    synth(
        E::Binary {
            op: BinaryOp::StrictEq,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        },
        span,
    )
}

fn cond(c: ast::Expr, then: ast::Expr, els: ast::Expr, span: Span) -> ast::Expr {
    synth(
        E::Cond {
            cond: Box::new(c),
            then: Box::new(then),
            els: Box::new(els),
        },
        span,
    )
}

fn named(name: &str, span: Span) -> ast::TypeExpr {
    let path = vec![ast::Ident {
        name: name.into(),
        span,
    }];
    ast::TypeExpr {
        kind: ast::TypeExprKind::Named { path, args: vec![] },
        span,
    }
}
