//! Does the program name a `cause`? An `Error`'s `cause` may hold a value of any type, so what
//! std does for one it leaves out of a program that names none: there no code reads an error's
//! cause unless through an `any`.

use crate::units::asked::Question;
use velt_syntax::ast::{self, Expr, ExprKind as E, ItemKind as I, Lit, ObjectProp as P};
use velt_syntax::ast::{Pattern, PatternKind, StmtKind as S, TypeExpr, TypeExprKind as T};
use velt_syntax::visit::{walk_module, Visit};

use crate::any_iface_sites::std_def;
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{self, Callee, Def, DefId, Intrinsic, TyId, TyKind};
use crate::units::Stage;

/// The class of what few errors have, their `cause` among it (std/prelude/errors.velt).
const EXTRAS: &str = "ErrorExtras";
/// The options an error's constructor takes.
const OPTIONS: &str = "ErrorOptions";
pub(crate) const CAUSE: &str = "cause";
const SETTER: &str = "set cause";
/// Its field with the options a cause is in.
const GIVEN: &str = "given";
/// Methods of `Object` that write the keys they are given.
const WRITERS: &[&str] = &["assign", "defineProperty", "defineProperties"];

/// Is class `d` what holds an error's `cause`?
pub(crate) fn holds_cause(cx: &Ctx, d: DefId) -> bool {
    cx.adt(d).is_some_and(|a| a.name == EXTRAS) && cx.declared_in_std(d)
}

/// Is `d` what holds an error's `cause`, or the options it is given in, in a program that gives none
/// ([`gives_cause`])? A
/// value of it then holds the text of a `stack` and nothing else: a walk over what a value may hold
/// (a closure or a weak collection that must stay on its task, a part of what a lock protects)
/// takes nothing from it, where the `unknown` of a cause would stand for every dynamic value of the
/// program, and every value with an error in it (an `AbortSignal`'s reason) would hold them.
pub(crate) fn holds_no_cause(cx: &Ctx, d: DefId) -> bool {
    is_holder(cx, d) && !gives_cause(cx)
}

/// [`holds_no_cause`] for the walk of live code, by what the program's text writes alone
/// ([`writes_cause`]).
pub(crate) fn holds_no_written_cause(cx: &Ctx, d: DefId) -> bool {
    is_holder(cx, d) && !writes_cause(cx)
}

/// Is `d` what holds an error's `cause`, or the options it is given in?
fn is_holder(cx: &Ctx, d: DefId) -> bool {
    holds_cause(cx, d) || cx.adt(d).is_some_and(|a| a.name == OPTIONS) && options(cx) == Some(d)
}

/// Does `d`, a class of std's, keep dynamic values as part of an error: its `cause`, or the `errors` of
/// an `AggregateError`? Any error may be one that does, so a walk over types would find in every
/// error what the program holds as `any` anywhere. With one error type (`throws::common`) a weak
/// collection in it is found where the error crosses to another task, which stops the program
/// (velt_vir glue/transfer.rs).
pub(crate) fn keeps_dynamic(cx: &Ctx, d: DefId) -> bool {
    crate::throws::common::common().rules
        && cx.declared_in_std(d)
        && (holds_cause(cx, d)
            || options(cx) == Some(d)
            || (cx.prelude_adt("Error")).is_some_and(|e| d != e && cx.class_extends(d, e)))
}

/// Is `m` the prelude `Error`'s getter or setter of `cause`?
pub(crate) fn is_accessor(cx: &Ctx, owner: DefId, m: DefId) -> bool {
    Some(owner) == cx.prelude_adt("Error")
        && [CAUSE, SETTER].iter().any(|k| of_error(cx, k) == Some(m))
}

/// Is `m` the prelude `Error`'s setter of `cause`?
pub(crate) fn is_setter(cx: &Ctx, m: DefId) -> bool {
    of_error(cx, SETTER) == Some(m)
}

/// The prelude `Error`'s method `key`.
fn of_error(cx: &Ctx, key: &str) -> Option<DefId> {
    let error = cx.prelude_adt("Error").and_then(|d| cx.adt(d))?;
    error.methods.get(key).map(|m| m.def)
}

/// The type of the options an error's constructor takes after its message, `ErrorOptions`, as the
/// error keeps them: an interface of fields alone is laid out as an object type of its own.
fn options(cx: &Ctx) -> Option<DefId> {
    let class = |t: TyId| match cx.ty.kind(cx.ty.opt_payload(t).unwrap_or(t)) {
        TyKind::Adt(d, _) => Some(*d),
        _ => None,
    };
    let error = cx.adt(cx.prelude_adt("Error")?)?;
    let extras = (error.fields.iter().filter_map(|f| class(f.ty))).find(|&d| holds_cause(cx, d))?;
    let given = cx.adt(extras)?.fields.iter().find(|f| f.name == GIVEN)?;
    class(given.ty)
}

/// The field of the options that holds a `cause`.
pub(crate) fn options_field(cx: &Ctx) -> Option<(DefId, u32)> {
    let d = options(cx)?;
    let i = cx.adt(d)?.fields.iter().position(|f| f.name == CAUSE)?;
    Some((d, i as u32))
}

/// The types of the fields of `d` that values of it make live: but a `cause`'s `unknown`
/// (`ErrorOptions`, which an error may hold and its constructor takes). A value there comes from code that
/// converts it, which makes `unknown` live itself.
pub(crate) fn field_types(cx: &Ctx, d: DefId) -> Vec<TyId> {
    let fields = cx.adt(d).map_or(&[][..], |a| &a.fields[..]);
    let held = |f: &&crate::defs::FieldInfo| f.name != CAUSE || !holds_dynamic(cx, f.ty);
    fields.iter().filter(held).map(|f| f.ty).collect()
}

/// Is `t`, a type in the code or the classes of errors, that of a `cause`: `unknown` as it is written,
/// `any` once types are erased, or made of one (`unknown | undefined`)?
pub(crate) fn holds_dynamic(cx: &Ctx, t: TyId) -> bool {
    cx.dynamic(t).is_some()
        || (crate::types::contents(cx.ty.kind(t)).into_iter()).any(|x| holds_dynamic(cx, x))
}

/// Does code or a type of the program name a `cause`, in its modules from `from` on: a property or
/// a member, or the text?
pub(crate) fn names_cause(cx: &Ctx, from: usize) -> bool {
    named(cx, from, true)
}

/// [`names_cause`], `reads`: also where it is only read.
fn named(cx: &Ctx, from: usize, reads: bool) -> bool {
    let mut own = cx.modules.iter().skip(from).filter(|m| !m.is_std);
    own.any(|m| named_in(&m.ast, reads))
}

/// [`named`] of one module.
fn named_in(m: &ast::Module, reads: bool) -> bool {
    let mut v = Named {
        found: false,
        reads,
    };
    walk_module(m, &mut v);
    v.found
}

/// Does the module name a `cause` ([`names_cause`]), and other than to read it ([`writes_cause`])?
pub(crate) fn of_module(m: &ast::Module) -> (bool, bool) {
    (named_in(m, true), named_in(m, false))
}

/// Does the program's text name a `cause` other than to read it, or what writes keys it is given? The
/// part of [`gives_cause`] that can be asked while bodies are still being checked: it reads the
/// program's own modules alone, and no definition of std. A program may still give one without
/// writing its name so (`JSON.parse(text) as ErrorOptions`, `[e.cause] = list`), so it is for a
/// question where `false` costs no more than memory.
fn writes_cause(cx: &Ctx) -> bool {
    *cx.cause_written.get_or_init(|| named(cx, 0, false))
}

/// May the program give an error a `cause`? Reading one (`e.cause`, `const { cause } = e`) gives
/// none, and std gives none of its own, so without this every error's is `undefined`, and an error
/// holds nothing of a dynamic type. One is given by
/// - options for a constructor: any value of type `ErrorOptions`, whatever it was made of, also in
///   an initializer, and where the class is called as a value;
/// - an assignment: the setter, or a write through an `any` by that name;
/// - what writes keys it is given (`Object.assign`, `Object.defineProperty`);
/// - an assertion of an error to a class it may not be of (`e as MyError`, std's `errorNotAs`), one
///   of any value in a `.ts` file, and a handler of a rejection with a type of its own (`reasonAs`):
///   what those throw has it as its cause;
/// - anything else that names a `cause` other than to read it: a literal's member may get to a
///   constructor through an `any`.
///
/// A write through an `any` by a key known only at run time (`o[k] = v`, `Reflect.set`) counts as none: libraries
/// write any field of any object so, and each error of a program that has one would stand for every
/// dynamic value. In a program that gives no other `cause`, such a write of an error's is a
/// `TypeError`, like one of a property its class doesn't have ([`unwritable`]).
///
/// Asked only once the program's bodies are checked.
pub(crate) fn gives_cause(cx: &Ctx) -> bool {
    *cx.cause_given.get_or_init(|| find_given(cx))
}

fn find_given(cx: &Ctx) -> bool {
    if writes_cause(cx) {
        return true;
    }
    // Not found: std's error is another than this knows, whose cause may be anything.
    let (Some(options), Some(set)) = (options(cx), of_error(cx, SETTER)) else {
        return true;
    };
    let not_as = [
        velt_common::std_hook!(error_not_as),
        velt_common::std_hook!(reason_as),
    ];
    let not_as = |d: DefId| matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f)) if not_as.contains(&f.name.as_str()));
    let mut found = false;
    // `std`: in a function or a type of std, which gives none of its own; but the compiler makes
    // functions there for the program too (an error's class as a value, called with an `any`).
    let mut look = |std: bool, e: &hir::Expr| {
        found |= match &e.kind {
            hir::ExprKind::Lit(_) => false,
            _ if std => to_options(cx, e, options),
            hir::ExprKind::Call { callee, args } => {
                is_options(cx, e.ty, options)
                    || match callee {
                        Callee::Def(m, _) => *m == set || not_as(*m),
                        // Through the table where a class has a `cause` of its own (`AbortError`).
                        Callee::Virtual { slot } => {
                            let class = args.first().and_then(|a| cx.class_of(a.ty));
                            let table = class.and_then(|(c, _)| cx.vtable_of(c));
                            table.is_some_and(|t| t.get(*slot as usize) == Some(&set))
                        }
                        Callee::Intrinsic(Intrinsic::AnySet) => args.get(1).is_some_and(is_cause),
                        _ => false,
                    }
            }
            _ => is_options(cx, e.ty, options),
        }
    };
    // By units, std's unit says which of its code gives one: reading a definition decodes it. (Asked
    // also while the std code the program has is still being found, `lazy_std::live_counted`.)
    let of_unit: Vec<DefId> = match cx.units_stage {
        Stage::App => cx.unit_sums.gives_options.clone(),
        _ => vec![],
    };
    let defs = of_unit
        .into_iter()
        .chain(cx.defs_past_std_unit(Question::Pass));
    each_expr(cx, defs, &mut look);
    found
}

/// Does code of the program, or what the compiler makes for it in std's modules (an error's class
/// called as a value), convert an `any` to the options a cause is given in? What that `any` holds
/// under the name isn't followed.
pub(crate) fn takes_any_options(cx: &Ctx) -> bool {
    let Some(options) = options(cx) else {
        return true;
    };
    if cx.units_stage == Stage::App && !cx.unit_sums.gives_options.is_empty() {
        return true;
    }
    let mut found = false;
    each_expr(cx, cx.defs_past_std_unit(Question::Pass), &mut |_, e| {
        found |= to_options(cx, e, options);
    });
    found
}

/// Is `d` std's `reasonAs`?
fn is_reason_as(cx: &Ctx, d: DefId) -> bool {
    let name = velt_common::std_hook!(reason_as);
    matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f)) if f.name == name)
}

/// The causes some code gives its errors ([`causes_given`]).
#[derive(Default, Hash, PartialEq, Eq)]
pub(crate) struct Causes {
    types: Vec<TyId>,
    /// One may be anything.
    any: bool,
    /// One is what a `catch` took, which is one of the values the program throws.
    caught: bool,
}

/// What [`causes_given`] asks of each expression: the options a cause is given in, and the setter.
fn asked(cx: &Ctx) -> Option<(DefId, DefId)> {
    Some((options(cx)?, of_error(cx, SETTER)?))
}

/// The causes `e`, in function `f`, gives.
fn causes_in(
    cx: &Ctx,
    (options, set): (DefId, DefId),
    f: Option<&hir::FnDef>,
    e: &hir::Expr,
    out: &mut Causes,
) {
    let Causes { types, any, caught } = out;
    let mut give = |x: &hir::Expr| types.push(crate::weak_threads::peel(x).ty);
    match &e.kind {
        hir::ExprKind::AdtLit { fields, .. } if is_options(cx, e.ty, options) => {
            fields.iter().for_each(&mut give)
        }
        hir::ExprKind::Call { callee, args } => match callee {
            Callee::Def(m, _) if *m == set => args.iter().skip(1).for_each(&mut give),
            Callee::Intrinsic(Intrinsic::AnySet) if args.get(1).is_some_and(is_cause) => {
                args.iter().skip(2).for_each(&mut give)
            }
            Callee::Def(m, _) if is_reason_as(cx, *m) => {
                let (again, others): (Vec<_>, Vec<_>) =
                    (args.iter()).partition(|x| crate::values_thrown::was_caught(cx, f, x));
                *caught |= !again.is_empty();
                others.into_iter().for_each(&mut give);
            }
            _ => *any |= to_options(cx, e, options),
        },
        _ => {}
    }
}

/// The causes the code of definition `d` gives, for a reload, which asks the edited ones alone.
pub(crate) fn causes_of(cx: &Ctx, d: DefId) -> Option<Causes> {
    let asked = asked(cx)?;
    let mut out = Causes::default();
    crate::names_errors::exprs_of(cx, d, &mut |f, e| causes_in(cx, asked, f, e, &mut out));
    out.types.sort_unstable_by_key(|t| t.0);
    out.types.dedup();
    Some(out)
}

/// The types of the causes the program's code gives its errors; `None` where one may be anything.
pub(crate) fn causes_given(cx: &Ctx) -> Option<Vec<TyId>> {
    if !gives_cause(cx) {
        return Some(vec![]);
    }
    let asked = asked(cx)?;
    let mut found = Causes::default();
    crate::names_errors::each_expr(cx, &mut |f, e| causes_in(cx, asked, f, e, &mut found));
    let Causes {
        types: mut out,
        any,
        caught,
    } = found;
    if caught {
        out.extend(crate::values_thrown::values_thrown(cx)?);
    }
    // A cause that is an error itself holds what the errors of the program do.
    let error = cx.prelude_adt("Error");
    let is_error = |t: TyId| {
        let class = cx.class_of(t).map(|(d, _)| d);
        class.is_some_and(|d| error.is_some_and(|e| cx.class_extends(d, e)))
    };
    out.retain(|&t| !is_error(t));
    (!any).then_some(out)
}

/// The definitions of `cx`, std's unit, that convert an `any` to the options a cause is given in
/// (`units::Summaries`): what [`find_given`] looks for in std's code.
pub(crate) fn giving_options(cx: &Ctx) -> Vec<DefId> {
    let Some(options) = options(cx) else {
        return vec![];
    };
    let gives = |&d: &DefId| {
        let mut found = false;
        each_expr(cx, std::iter::once(d), &mut |_, e| {
            found |= to_options(cx, e, options);
        });
        found
    };
    (0..cx.info.len() as u32).map(DefId).filter(gives).collect()
}

/// Is `e` the conversion of an `any` to the options?
fn to_options(cx: &Ctx, e: &hir::Expr, options: DefId) -> bool {
    let to = Intrinsic::AnyTo;
    matches!(&e.kind, hir::ExprKind::Call { callee: Callee::Intrinsic(i), .. } if *i == to || *i == Intrinsic::AnyToExact)
        && is_options(cx, e.ty, options)
}

/// Every expression of the definitions `defs`, of their bodies and of the initializers outside
/// them, with whether its definition is std's.
fn each_expr(cx: &Ctx, defs: impl Iterator<Item = DefId>, look: &mut dyn FnMut(bool, &hir::Expr)) {
    for d in defs {
        let (i, std) = (d.0 as usize, std_def(cx, d));
        match cx.defs.get(i).and_then(|d| d.as_ref()) {
            Some(Def::Fn(f)) => crate::visit::exprs(&f.body.block, &mut |e| look(std, e)),
            Some(Def::Global(g)) => crate::visit_ref::exprs_in(&g.init, &mut |e| look(std, e)),
            Some(Def::Adt(a)) => {
                let defaults = a.fields.iter().filter_map(|f| f.default.as_ref());
                let inits = a.inherited_inits.iter().map(|i| &i.init);
                for e in defaults.chain(inits) {
                    crate::visit_ref::exprs_in(e, &mut |e| look(std, e));
                }
            }
            _ => {}
        }
        // What runs outside the bodies as it was checked: a field's initializer, a static one's, a
        // module constant's.
        let exprs: Vec<&hir::Expr> = match &cx.info[i] {
            DefInfo::Global(g) => g.init.iter().collect(),
            DefInfo::Adt(a) => (a.fields.iter().filter_map(|f| f.default.as_ref()))
                .chain(a.redefined.iter().filter_map(|r| r.init.as_ref()))
                .collect(),
            _ => vec![],
        };
        for e in exprs {
            crate::visit_ref::exprs_in(e, &mut |e| look(std, e));
        }
    }
}

/// Is `key` the text `cause`, written out?
fn is_cause(key: &hir::Expr) -> bool {
    matches!(&key.kind, hir::ExprKind::Lit(hir::Lit::Str(s)) if s == CAUSE)
}

/// Is `m` the setter of an error's `cause` in a program that gives none ([`gives_cause`])? No write
/// through an `any` may reach it: what the program is checked and compiled with rests on every
/// error's `cause` being `undefined`.
pub(crate) fn unwritable(cx: &Ctx, m: DefId) -> bool {
    is_setter(cx, m) && !gives_cause(cx)
}

/// Is `t` the type `ErrorOptions`, or that or nothing?
fn is_options(cx: &Ctx, t: TyId, options: DefId) -> bool {
    let t = cx.ty.opt_payload(t).unwrap_or(t);
    // Asked first once the bodies are readied for lowering (`crate::readonly`), the object type of
    // its fields stands for it there.
    let twin = cx.readonly_twins.get(&options).map(|t| t.0);
    matches!(cx.ty.kind(t), TyKind::Adt(d, _) if *d == options || Some(*d) == twin)
}

struct Named {
    found: bool,
    /// Does reading a `cause` count?
    reads: bool,
}

impl Named {
    fn name(&mut self, n: &ast::Ident) {
        self.found |= n.name == CAUSE;
    }

    /// The property a member expression names: a `cause`, or, where only what gives one counts,
    /// what writes the keys it is given.
    fn member(&mut self, prop: &ast::Ident) {
        match self.reads {
            true => self.name(prop),
            false => self.found |= WRITERS.contains(&prop.name.as_str()),
        }
    }

    fn pattern(&mut self, p: Option<&Pattern>) {
        match p.map(|p| &p.kind) {
            Some(PatternKind::Object { fields, .. }) => fields.iter().for_each(|(k, p)| {
                if self.reads {
                    self.name(k);
                }
                self.pattern(Some(p));
            }),
            Some(PatternKind::Array { elems, .. }) => {
                elems.iter().for_each(|p| self.pattern(Some(p)));
            }
            Some(PatternKind::Default { pattern, .. }) => self.pattern(Some(pattern)),
            _ => {}
        }
    }

    fn sig(&mut self, s: &ast::FnSig) {
        self.name(&s.name);
        for p in &s.params {
            // A constructor's may be a property too.
            self.name(&p.name);
            self.pattern(p.pattern.as_deref());
        }
    }
}

impl<'a> Visit<'a> for Named {
    fn item(&mut self, i: &'a ast::Item) {
        match &i.kind {
            I::Class(t) | I::Struct(t) => {
                t.fields.iter().for_each(|f| self.name(&f.name));
                t.methods.iter().for_each(|m| self.sig(&m.decl.sig));
            }
            I::Interface(i) => {
                i.fields.iter().for_each(|f| self.name(&f.name));
                i.methods.iter().for_each(|m| self.sig(&m.sig));
            }
            _ => {}
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, _: &'a ast::Block) {
        self.sig(sig);
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        match &s.kind {
            S::ForOf { pattern, .. } => self.pattern(Some(pattern)),
            S::Try { catch, .. } => {
                self.pattern(catch.as_ref().and_then(|(p, _)| p.as_deref()));
            }
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        self.pattern(Some(&v.pattern));
    }

    fn expr(&mut self, e: &'a Expr) {
        match &e.kind {
            E::Member { prop, .. } => self.member(prop),
            // Also what no type of the program declares: an error's own setter.
            E::Assign { target, .. } => {
                if let E::Member { prop, .. } = &target.kind {
                    self.name(prop);
                }
            }
            E::Lit(Lit::Str(s)) => self.found |= s == CAUSE,
            E::Object(props) => props.iter().for_each(|p| match p {
                P::KeyValue(k, _) | P::Shorthand(k) => self.name(k),
                P::Method(f) => self.sig(&f.sig),
                P::Spread(_) => {}
            }),
            E::Arrow { params, .. } => {
                params
                    .iter()
                    .for_each(|p| self.pattern(p.pattern.as_deref()));
            }
            _ => {}
        }
    }

    fn ty(&mut self, t: &'a TypeExpr) {
        match &t.kind {
            T::Object(fields) | T::IndexSig { fields, .. } => {
                fields.iter().for_each(|f| self.name(&f.name));
            }
            T::Literal(l) => self.found |= matches!(&l.lit, Lit::Str(s) if s == CAUSE),
            _ => {}
        }
    }
}
