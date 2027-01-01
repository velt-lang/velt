//! What a kept check's reload (crate `kept`, dev-warm-front-end.md step 3 "C3") checks before
//! it trusts the kept context with an edit: the functions edited, found by an unambiguous name;
//! that the edit moves no other definition; what the source rewrites and scans find of the
//! whole program; and what the other bodies' checks read of an edited function.

use std::fmt::{Debug, Write as _};
use std::hash::Hasher;

use velt_syntax::ast::{self, ItemKind};
use velt_syntax::bodies::Owner;

use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnSource, ThrowSrc};
use crate::hir::{DefId, TyId, TyKind};
use crate::kept_imports::{with_names_of, IMPORTS};
use crate::source_answers::OfModule;
use crate::SourceModule;
use velt_common::Span;

/// What the source rewrites and scans found of a program (`check_timed`), as hashes: of each
/// rewritten module's syntax tree, and of everything else they hand the check (the scans'
/// facts, the rewrites' side outputs and diagnostics). A reload whose edit changes any of them,
/// but for the edited modules' own trees, needs the cold check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Facts {
    pub modules: Vec<u64>,
    pub rest: Vec<u64>,
    /// The files those have places of (`Span`), by number.
    pub files: Vec<u32>,
}

/// Hashes what it is written (`Debug` output) without keeping it, but for the numbers of the
/// expressions (`ast::NodeId`): they count a file's expressions, so an edit that adds one gives
/// everything after it another.
#[derive(Default)]
struct HashWrite {
    hash: std::collections::hash_map::DefaultHasher,
    at: InId,
    file: InId,
    /// The numbers written as `FileId(<number>)`.
    files: Vec<u32>,
}

/// Where a [`HashWrite`] is in `NodeId(<number>)`, written in these four pieces.
#[derive(Default, PartialEq)]
enum InId {
    #[default]
    Out,
    /// After `NodeId`, which a string literal may be as well.
    Name,
    Number,
}

const ID: &str = "NodeId";

impl HashWrite {
    /// Notes the file of a place, which `Span` is written with.
    fn note_file(&mut self, s: &str) {
        self.file = match (&self.file, s) {
            (_, "FileId") => InId::Name,
            (InId::Name, "(") => InId::Number,
            (InId::Number, n) => {
                self.files.extend(n.parse::<u32>());
                InId::Out
            }
            _ => InId::Out,
        };
    }
}

impl std::fmt::Write for HashWrite {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.note_file(s);
        match self.at {
            InId::Out if s == ID => self.at = InId::Name,
            InId::Out => self.hash.write(s.as_bytes()),
            InId::Name if s == "(" => self.at = InId::Number,
            InId::Name => {
                self.at = InId::Out;
                self.hash.write(ID.as_bytes());
                return self.write_str(s);
            }
            InId::Number if s == ")" => self.at = InId::Out,
            InId::Number => {}
        }
        Ok(())
    }
}

/// The hash of `x`'s `Debug` output, without the numbers of the expressions in it.
pub(crate) fn hash_of(x: &dyn Debug) -> u64 {
    hash_and_files(x).0
}

/// [`hash_of`], and the files `x` has places of.
fn hash_and_files(x: &dyn Debug) -> (u64, Vec<u32>) {
    let mut w = HashWrite::default();
    let _ = write!(w, "{x:?}");
    if w.at == InId::Name {
        w.hash.write(ID.as_bytes());
    }
    (w.hash.finish(), w.files)
}

/// The hash of a module's syntax tree, by its exact encoding (`velt_syntax::codec`), every field
/// and span of it: a reload hashes every module of the program, and this takes a fraction of the
/// time of its `Debug` output.
pub(crate) fn hash_of_module(m: &SourceModule) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(&velt_syntax::encode_module(&m.ast, m.file));
    h.finish()
}

/// What a check found that a reload from it (`crate::kept`) compares with what the edited program
/// has (`Ctx::for_reload`).
#[derive(Clone, Default)]
pub(crate) struct ForReload {
    /// Before generated code (`analysis::before_generated`): the generic methods called through
    /// `any`, by their type, and the types whose objects carry their own key order for a write by
    /// another way than their type.
    pub any_called_methods: Vec<(DefId, DefId)>,
    pub dynamic_orders: Vec<DefId>,
    /// The key orders the generators were told of the types they were asked about: the field indices, or that each
    /// object has its own (`crate::generated`).
    pub model_orders: std::cell::RefCell<rustc_hash::FxHashMap<DefId, (Vec<u32>, bool)>>,
    /// The rounds of the check ended with a warning of their own (`rounds::run`: a `catch` that
    /// misses errors), which no single round gives.
    pub rounds_warned: bool,
    /// What the source rewrites and scans found; `None` unless the check keeps itself.
    pub source_facts: Option<std::sync::Arc<Facts>>,
    /// What the bodies go by of each module's source, of which an edited module may give others.
    /// Empty unless the check keeps itself.
    pub answers: std::sync::Arc<Vec<Option<OfModule>>>,
    /// The functions whose errors another body's check asked for (`Ctx::note_errors_asked`).
    pub errors_asked: rustc_hash::FxHashSet<DefId>,
    /// The std modules the driver served for the check, which the kept check owns: a pass after the
    /// bodies that asks for one gets it, as it did in the check.
    pub served: Option<&'static crate::StdLoads>,
    /// The parts of std that the versions before this one used ([`crate::Loads::std_before`]).
    pub std_before: std::sync::Arc<rustc_hash::FxHashSet<String>>,
    /// Those of them that came after the kept check, whose blocks of std's code are still to be walked.
    pub std_since: Vec<String>,
    /// The bodies are checked again: what a pass asks for is given from `served`. (A body that asks
    /// for a module it didn't need before is refused, `body::lazy_std::reach_again`.)
    pub past_bodies: bool,
    /// The generated code demanded when the check was kept (`crate::kept::stash`).
    pub kept_demand: Option<Vec<(DefId, Vec<TyId>)>>,
    /// The functions a pass over the unit's looks at, where it is asked of these alone (`crate::kept_block`):
    /// each with the closures it makes.
    pub only: Option<std::rc::Rc<rustc_hash::FxHashSet<DefId>>>,
    /// The graph of the libraries' functions, on its way to the answers kept (`crate::kept_rules::Rules`).
    pub libraries: std::cell::RefCell<Option<std::rc::Rc<crate::ownership::Libraries>>>,
    /// The types of the values the edited bodies converted to `any` before (`crate::kept_views`).
    pub converted_before: rustc_hash::FxHashSet<TyId>,
    /// This check is a reload whose program says the calls and types the kept one says (`crate::kept_calls`).
    pub same_calls: bool,
    /// What the bodies asked about the types there are, when the check keeps itself.
    pub types_asked: std::cell::RefCell<std::collections::BTreeSet<crate::units::asked::Question>>,
    /// How many definitions and implementations the kept check has.
    pub had: (u32, usize),
}

impl Facts {
    pub(crate) fn of(modules: &[SourceModule], rest: &[&dyn Debug]) -> Facts {
        let (rest, files): (Vec<_>, Vec<_>) = rest.iter().map(|x| hash_and_files(x)).unzip();
        let mut files = files.concat();
        files.sort_unstable();
        files.dedup();
        Facts {
            modules: (crate::kept_scans::each("hash", modules, |_, m| hash_of_module(m)).iter())
                .map(|h| **h)
                .collect(),
            rest,
            files,
        }
    }
}

/// The name the dev loop's change detection gives a method (`veltc` `dev::edits`): `T.m`, with
/// `get `, `set ` or `static ` before `m` for a getter, a setter or a static method, so that no
/// two members of a type share one unless they are overloads (which a reload refuses).
pub fn member_name(ty: &str, m: &ast::Method) -> String {
    let stat = if m.is_static { "static " } else { "" };
    let kind = match (m.is_getter, m.is_setter) {
        (true, _) => "get ",
        (_, true) => "set ",
        _ => "",
    };
    format!("{ty}.{stat}{kind}{}", m.decl.sig.name.name)
}

/// The name of a body of the top-level declaration `item` (its name), as the dev loop names it:
/// `greet`, `User.constructor`, a method's [`member_name`], and for the function literals of an
/// initializer the variable's or static field's: `const App`, `const User.make`.
pub fn body_name(item: &str, of: Owner) -> String {
    match of {
        Owner::Function(_) => item.to_string(),
        Owner::Constructor => format!("{item}.constructor"),
        Owner::Method(m) => member_name(item, m),
        Owner::Variable(name) => format!("const {}", name.name),
        Owner::Static(f) => format!("const {item}.{}", f.name.name),
    }
}

/// Code that a reload checks again: a function, or a variable's or static field's initializer.
#[derive(Clone, Copy)]
pub(crate) enum Code<'a> {
    Fn(&'a ast::FnDecl),
    Init(&'a ast::Expr),
}

impl Code<'_> {
    pub(crate) fn span(&self) -> velt_common::Span {
        match self {
            Code::Fn(f) => f.body.span,
            Code::Init(e) => e.span,
        }
    }
}

/// Where a [`Code`] is in its item.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Member {
    /// The function or variable itself.
    Item,
    Ctor,
    Method(usize),
    /// The initializer of this field, a static one.
    Static(usize),
}

/// The function named `name` among `cx`'s definitions, or the module constant after `const `.
pub(crate) fn find_fn(cx: &Ctx, name: &str) -> Result<DefId, String> {
    let constant = name.strip_prefix("const ");
    let is = |d: &DefId| match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => f.name == name,
        DefInfo::Global(g) => Some(&*g.name) == constant,
        _ => false,
    };
    (0..cx.defs.len() as u32)
        .map(DefId)
        .find(is)
        .ok_or_else(|| format!("no function `{name}`"))
}

/// The definition with the code named `name` ([`body_name`]) in the module at `module` (its
/// canonical path): it, its module and where the code is there; an error when there is none or
/// more than one of that name.
pub(crate) fn find_code(cx: &Ctx, module: &str, name: &str) -> Result<Found, String> {
    let m = (0..cx.modules.len())
        .find(|&m| cx.modules[m].path == module)
        .ok_or_else(|| format!("no module `{module}`"))?;
    let mut found: Vec<(usize, Member)> = vec![];
    for (i, item) in cx.modules[m].ast.items.iter().enumerate() {
        match &item.kind {
            ItemKind::Function(f) if f.sig.name.name == name => found.push((i, Member::Item)),
            ItemKind::Var(v) => {
                let named = matches!(&v.pattern.kind, ast::PatternKind::Ident(id)
                    if name.strip_prefix("const ") == Some(&id.name));
                found.extend(named.then_some((i, Member::Item)));
            }
            ItemKind::Class(t) | ItemKind::Struct(t) => {
                let ty = &t.name.name;
                if t.constructor.is_some() && body_name(ty, Owner::Constructor) == name {
                    found.push((i, Member::Ctor));
                }
                (t.methods.iter().enumerate())
                    .filter(|(_, x)| member_name(ty, x) == name)
                    .for_each(|(k, _)| found.push((i, Member::Method(k))));
                (t.fields.iter().enumerate())
                    .filter(|(_, f)| f.is_static && body_name(ty, Owner::Static(f)) == name)
                    .for_each(|(k, _)| found.push((i, Member::Static(k))));
            }
            _ => {}
        }
    }
    let at = match found[..] {
        [at] => at,
        [] => return Err(format!("no `{name}` in `{module}`")),
        _ => return Err(format!("more than one `{name}` in `{module}`")),
    };
    let code = code_at(&cx.modules[m].ast, at);
    let is = |d: DefId| match (&cx.info[d.0 as usize], code) {
        (DefInfo::Fn(f), Some(Code::Fn(decl))) => {
            matches!(f.source.get(), Some(FnSource::Decl(x)) if std::ptr::eq(x, decl))
        }
        (DefInfo::Global(g), Some(Code::Init(e))) => g.src.init.is_some_and(|x| std::ptr::eq(x, e)),
        _ => false,
    };
    (0..cx.defs.len())
        .map(|i| DefId(i as u32))
        .find(|&d| is(d))
        .map(|d| (d, m, at))
        .ok_or_else(|| format!("`{name}` has no definition"))
}

/// Edited code: its definition, its module and where it is there ([`find_code`]).
pub(crate) type Found = (DefId, usize, (usize, Member));

/// Everything `edited` (module and name) of `cx`, found in its modules before any is swapped for that of
/// `modules`: the bodies ([`find_code`]), and the index of each module with an edit, the names of its
/// imports among them.
pub(crate) fn find_edited(
    cx: &Ctx,
    modules: &[SourceModule],
    edited: &[(String, String)],
) -> Result<(Vec<Found>, Vec<usize>), String> {
    let (mut found, mut of) = (vec![], vec![]);
    for (module, name) in edited {
        let m = match name == IMPORTS {
            true => (cx.modules.iter().position(|m| m.path == *module))
                .ok_or_else(|| format!("no module `{module}`"))?,
            false => {
                let code = find_code(cx, module, name)?;
                found.push(code);
                code.1
            }
        };
        (modules.get(m))
            .filter(|n| n.path == cx.modules[m].path)
            .ok_or("the modules moved")?;
        of.push(m);
    }
    of.sort_unstable();
    of.dedup();
    Ok((found, of))
}

/// The code at `at` among `m`'s items ([`find_code`]).
pub(crate) fn code_at(m: &ast::Module, (i, member): (usize, Member)) -> Option<Code<'_>> {
    code_in(&m.items.get(i)?.kind, member)
}

fn code_in(kind: &ItemKind, member: Member) -> Option<Code<'_>> {
    match (kind, member) {
        (ItemKind::Function(f), Member::Item) => Some(Code::Fn(f)),
        (ItemKind::Var(v), Member::Item) => v.init.as_ref().map(Code::Init),
        (ItemKind::Class(t) | ItemKind::Struct(t), Member::Ctor) => {
            t.constructor.as_ref().map(Code::Fn)
        }
        (ItemKind::Class(t) | ItemKind::Struct(t), Member::Method(k)) => {
            Some(Code::Fn(&t.methods.get(k)?.decl))
        }
        (ItemKind::Class(t) | ItemKind::Struct(t), Member::Static(k)) => {
            t.fields.get(k)?.default.as_ref().map(Code::Init)
        }
        _ => None,
    }
}

/// Makes the code of `kind` at `member` a copy of `code`; whether both have it.
fn put_code(kind: &mut ItemKind, member: Member, code: Code) -> bool {
    fn put<T: Clone>(to: Option<&mut T>, from: &T) -> bool {
        to.map(|t| t.clone_from(from)).is_some()
    }
    match (kind, member, code) {
        (ItemKind::Function(f), Member::Item, Code::Fn(c)) => put(Some(f), c),
        (ItemKind::Var(v), Member::Item, Code::Init(e)) => put(v.init.as_mut(), e),
        (ItemKind::Class(t) | ItemKind::Struct(t), Member::Ctor, Code::Fn(c)) => {
            put(t.constructor.as_mut(), c)
        }
        (ItemKind::Class(t) | ItemKind::Struct(t), Member::Method(k), Code::Fn(c)) => {
            put(t.methods.get_mut(k).map(|m| &mut m.decl), c)
        }
        (ItemKind::Class(t) | ItemKind::Struct(t), Member::Static(k), Code::Init(e)) => {
            put(t.fields.get_mut(k).and_then(|f| f.default.as_mut()), e)
        }
        _ => false,
    }
}

/// Gives the declaration at `member` of `kind` the places that go with its initializer's end from
/// `old`: its own end (an arrow's expression may be the last of it), and those of the type the
/// parser gives a static field without one, which is where its initializer is.
fn same_end(kind: &mut ItemKind, old: &ItemKind, member: Member) {
    match (kind, old, member) {
        (ItemKind::Var(v), ItemKind::Var(old), Member::Item) => v.span = old.span,
        (
            ItemKind::Class(t) | ItemKind::Struct(t),
            ItemKind::Class(old) | ItemKind::Struct(old),
            Member::Static(k),
        ) => {
            let (Some(f), Some(old)) = (t.fields.get_mut(k), old.fields.get(k)) else {
                return;
            };
            f.span = old.span;
            // (`f` has the old initializer by now, and still the type of the new one.)
            let made = old.default.as_ref().is_some_and(|e| old.ty.span == e.span);
            if made && f.ty.span.lo == old.ty.span.lo {
                f.ty.clone_from(&old.ty);
            }
        }
        _ => {}
    }
}

/// Does the edit from `old` to `new` (the same module before and after, the code at
/// `edited` changed) leave every other definition where it was? The kept context holds the
/// other definitions' checked code with their old positions, which lowering resolves against
/// the new text (`file:line:col` strings, closure names). An edit that changes a body's length
/// moves nothing as long as the body's room takes it (`velt_common::Room`, the blanks a dev
/// build leaves before its closing brace); one that outgrows it needs the cold check.
pub(crate) fn others_stay(
    old: &ast::Module,
    new: &ast::Module,
    edited: &[(usize, Member)],
) -> bool {
    // (New ones come last: `kept_more`.)
    if old.items.len() > new.items.len() {
        return false;
    }
    old.items
        .iter()
        .zip(&new.items)
        .enumerate()
        .all(|(i, (a, b))| {
            let here: Vec<Member> = (edited.iter())
                .filter(|(at, _)| *at == i)
                .map(|(_, m)| *m)
                .collect();
            if here.is_empty() {
                // (An import's names are bound again: `kept_imports`.)
                let named = || with_names_of(b, a).is_some_and(|b| hash_of(a) == hash_of(&b));
                return hash_of(a) == hash_of(b) || named();
            }
            // The edited code as it was, in the new item: what is left to differ is
            // where the rest of the item is.
            let mut b = b.clone();
            for m in here {
                match code_in(&a.kind, m) {
                    Some(code) if put_code(&mut b.kind, m, code) => {
                        same_end(&mut b.kind, &a.kind, m)
                    }
                    _ => return false,
                }
            }
            b.span = a.span;
            hash_of(a) == hash_of(&b)
        })
}

/// What other bodies' checks read of a definition that its own code can change ([`signature`]).
#[derive(PartialEq, Eq)]
pub(crate) struct Signature {
    /// Its type, or a function's result type (either may be inferred).
    ty: TyId,
    /// What a function throws, and whether it takes its `this` from around it.
    thrown: Thrown,
    inherits_this: bool,
    /// What tells whether a function may give back a wrapper as the type of a function it is given,
    /// which decides what the function it gives back throws (`throws::wrappers`).
    wraps: (bool, Vec<String>),
    /// The same as the types tell it ([`Ctx::wrappers_by`]).
    wrappers: Vec<(Span, Option<Span>)>,
    /// Of a variable: kept in the module state, or evaluated where it is used, and then its
    /// value where that is code or a static atomic, which others know by itself. (That of one that
    /// is made is asked for, `hir::is_made`; the code that may hold a copy of any other is checked
    /// again with it: whoever asks for the reload names it, `veltc` `dev/edits/users.rs`.)
    stored: bool,
    value: Option<u64>,
    /// Whether a variable's value is of a widening literal type (`Ctx::widening_values`).
    widening: Option<u8>,
    /// The closures named in the type (a closure's type is itself, whatever it takes and gives):
    /// the parameters, the result and the errors of each.
    closures: Vec<(DefId, Vec<TyId>, TyId, Thrown)>,
}

/// What a function throws, as its throw sources: two are the same when the sources are, wherever
/// they stand.
///
/// What they throw (`throws::srcs_now`) is asked only where they differ ([`same_signature`]): the
/// answer may be an error union no code has yet, which would then come before those the passes
/// after the bodies' check make, and take the first one's number. And not of a function whose errors no
/// body's check asked for (`ForReload::errors_asked`): the inference after the bodies finds them again,
/// and a kept lowering compares what can throw.
#[derive(Clone, Default)]
pub(crate) struct Thrown(Vec<ThrowSrc>);

impl PartialEq for Thrown {
    fn eq(&self, other: &Thrown) -> bool {
        let anywhere = |t: &Thrown| -> Vec<String> {
            let at = |s: &ThrowSrc| s.used_at(velt_common::Span::DUMMY, |t| t);
            t.0.iter().map(|s| format!("{:?}", at(s))).collect()
        };
        anywhere(self) == anywhere(other)
    }
}

impl Eq for Thrown {}

/// Do other bodies' checks read the same of `def`, checked again, as before (`old`)?
pub(crate) fn same_signature(cx: &mut Ctx, def: DefId, old: &Signature) -> bool {
    let mut now = signature(cx, def);
    let asked = cx.for_reload.errors_asked.contains(&def);
    let mut throws = |now: &mut Thrown, old: &Thrown| {
        if now != old && crate::throws::srcs_now(cx, &now.0) == crate::throws::srcs_now(cx, &old.0)
        {
            now.clone_from(old);
        }
    };
    match asked {
        true => throws(&mut now.thrown, &old.thrown),
        false => now.thrown.clone_from(&old.thrown),
    }
    for (a, b) in now.closures.iter_mut().zip(&old.closures) {
        throws(&mut a.3, &b.3);
    }
    now == *old
}

/// Are the declarations in the code of `old` (functions, classes, enums, interfaces) the same in
/// `new`'s, where they were? Each is a definition of its own (`collect::nested`) the first check
/// made, which a second check of the code around it finds again and uses as it is, its body and
/// initializers with it.
pub(crate) fn same_nested_items(old: Code, new: Code) -> bool {
    nested_items(old) == nested_items(new)
}

/// Is there such a declaration in `code`?
pub(crate) fn declares(code: Code) -> bool {
    !nested_items(code).is_empty()
}

fn nested_items(code: Code) -> Vec<u64> {
    struct Items(Vec<u64>);
    impl<'a> velt_syntax::visit::Visit<'a> for Items {
        fn item(&mut self, item: &'a ast::Item) {
            self.0.push(hash_of(item));
        }
    }
    let mut found = Items(vec![]);
    match code {
        Code::Fn(f) => velt_syntax::visit::walk_fn(f, &mut found),
        Code::Init(e) => velt_syntax::visit::walk_expr(e, &mut found),
    }
    found.0
}

/// Does `new` have the same expression as `old` at `place`, a place in `old`'s text? (One that is no
/// expression's isn't found.)
pub(crate) fn same_at(old: Code, new: Code, place: Span) -> bool {
    struct At(Span, Vec<u64>);
    impl<'a> velt_syntax::visit::Visit<'a> for At {
        fn expr(&mut self, e: &'a ast::Expr) {
            if e.span == self.0 {
                self.1.push(hash_of(e));
            }
        }
    }
    let of = |code: Code| {
        let mut found = At(place, vec![]);
        match code {
            Code::Fn(f) => velt_syntax::visit::walk_fn(f, &mut found),
            Code::Init(e) => velt_syntax::visit::walk_expr(e, &mut found),
        }
        found.1
    };
    let was = of(old);
    !was.is_empty() && was == of(new)
}

/// The definitions made of the declaration `decl`; `None` for one made of a copy of it, which the
/// edited text does not reach.
pub(crate) fn same_source<'c>(
    cx: &'c Ctx,
    decl: &'c ast::FnDecl,
) -> impl Iterator<Item = Option<DefId>> + 'c {
    (0..cx.defs.len() as u32).map(DefId).filter_map(move |d| {
        let crate::defs::DefInfo::Fn(f) = &cx.info[d.0 as usize] else {
            return None;
        };
        // (Its second definition is made again beside it, `collect/jsx_written.rs`.)
        if crate::collect::jsx_written::is_second(&f.name) {
            return None;
        }
        let Some(crate::defs::FnSource::Decl(of)) = f.source.get() else {
            return None;
        };
        let (a, b) = (of.body.span, decl.body.span);
        let same = (a.file, a.lo, a.hi) == (b.file, b.lo, b.hi);
        same.then(|| std::ptr::eq(of, decl).then_some(d))
    })
}

/// Is this variable's value a function, or does it hold one, without being made by a function of its
/// own (`hir::is_made`), or is it a static atomic, a word of the program's data, or anything else
/// that is written as a call and is none (`Symbol("a")`)?
fn known_by_itself(cx: &Ctx, g: &crate::defs::GlobalInfo) -> bool {
    use crate::hir::ExprKind as E;
    let Some(e) = &g.init else { return false };
    if g.src.init.is_some_and(velt_syntax::bodies::is_made) && !crate::hir::is_made(e) {
        return true;
    }
    let mut code = false;
    let mut look = |e: &crate::hir::Expr| code |= matches!(e.kind, E::Closure(_) | E::FnRef(..));
    crate::visit_ref::exprs_in(e, &mut look);
    crate::body::expr::static_atomic_init(cx, e) || code && !crate::hir::is_made(e)
}

/// The hash of a variable's value, without where its expressions end: a function literal in it is a
/// function of its own (its closure's), whose length moves the end of what it is in.
fn value_of(init: Option<&crate::hir::Expr>) -> u64 {
    struct Starts;
    impl crate::visit::VisitMut for Starts {
        fn expr(&mut self, e: &mut crate::hir::Expr) {
            e.span.hi = e.span.lo;
        }
    }
    let mut init = init.cloned();
    if let Some(e) = &mut init {
        crate::visit::expr(e, &mut Starts);
    }
    hash_of(&init)
}

/// What other bodies' checks read of the function or variable `def`: a function's result type when
/// inferred, and what it throws, which decides
/// whether a caller's `catch` can be reached; a variable's type and how it is kept. (A function's
/// parameters' modes and the rest come from the passes, which a reload runs again over the whole
/// program.)
pub(crate) fn signature(cx: &Ctx, def: DefId) -> Signature {
    let thrown = |cx: &Ctx, d: DefId| {
        let srcs = cx.try_fn(d).map(|f| f.throw_srcs.clone());
        Thrown(srcs.unwrap_or_default())
    };
    let mut sig = match &cx.info[def.0 as usize] {
        DefInfo::Global(g) => Signature {
            ty: g.ty,
            thrown: Thrown::default(),
            inherits_this: false,
            wraps: Default::default(),
            wrappers: vec![],
            stored: g.stored,
            value: (!g.stored && known_by_itself(cx, g)).then(|| value_of(g.init.as_ref())),
            widening: (g.src.init).and_then(|e| cx.widening_values.get(&e.span).copied()),
            closures: vec![],
        },
        _ => {
            let f = cx.fn_info(def);
            let (ty, inherits_this) = (f.ret, f.inherits_this);
            let wraps = match f.source.get() {
                Some(FnSource::Decl(d)) => crate::throws::gives_wrappers(&d.sig, &d.body),
                _ => Default::default(),
            };
            Signature {
                ty,
                thrown: thrown(cx, def),
                inherits_this,
                wraps,
                wrappers: cx.wrappers_by(def),
                stored: false,
                value: None,
                widening: None,
                closures: vec![],
            }
        }
    };
    let mut types = vec![sig.ty];
    while let Some(t) = types.pop() {
        let mut found = vec![];
        cx.ty.visit(t, &mut |k| {
            if let TyKind::Closure(c) = k {
                found.push(*c);
            }
        });
        for c in found {
            if sig.closures.iter().any(|(d, ..)| *d == c) {
                continue;
            }
            let Some(f) = cx.try_fn(c) else { continue };
            let (params, ret) = (f.params.iter().map(|p| p.ty).collect::<Vec<_>>(), f.ret);
            types.extend(params.iter().copied().chain([ret]));
            let throws = thrown(cx, c);
            sig.closures.push((c, params, ret, throws));
        }
    }
    sig
}

/// The rest of `crate::analyze` for a clone of a kept check whose edited bodies were checked
/// again (`kept`), and what the round loop of `check_timed` would do with it: the program, or why it
/// needs the cold check (another round, a generator, a diagnostic past the first `before`, which
/// the cold check reports). With the program, its diagnostics (the warnings of the code the edit
/// left alone).
pub(crate) fn reanalyze(
    mut cx: Ctx,
    opts: crate::CheckOptions,
    before: usize,
    mut assumed: crate::body::lazy_std::Assumed,
) -> Result<(crate::hir::Program, velt_common::Diagnostics), String> {
    let root = cx.root;
    debug_assert!(
        cx.knows_classes(&assumed),
        "ICE: a class with an added field left untold"
    );
    // The kept context checked the generated code for the instances the code demanded then.
    if let Some(kept) = cx.for_reload.kept_demand.take() {
        if kept != crate::demanded(&mut cx) {
            return Err("other generated code".into());
        }
    }
    cx.for_reload.past_bodies = true;
    if crate::analysis::before_generated_differs(&mut cx) {
        return Err("other key orders or methods called through `any`".into());
    }
    crate::analyze_after_phase(&mut cx);
    // Such a pass went on without it: a conversion a cold check writes with a function of the module
    // is a panic here.
    if cx.std_missed || cx.load_refused() {
        return Err("a pass after the bodies needs a std module the kept check didn't have".into());
    }
    cx.report_missing_hooks();
    let root_mod = cx.modules[root];
    let entry = crate::main_fn::check_main(&mut cx, root, root_mod, opts.require_main);
    crate::lock_copies::check(&mut cx, entry);
    crate::alias_expand::check_unused_aliases(&mut cx);
    if cx.diags.len() > before || crate::error_count(&cx) > 0 {
        let d = (cx.diags.get(before)).or_else(|| cx.diags.iter().find(|d| d.is_error()));
        return Err(format!(
            "it reports something: {}",
            d.map_or("", |d| &d.message)
        ));
    }
    let left = crate::timings::pass("kept: unfinished", || {
        crate::rounds::unfinished(&mut cx, &mut assumed)
    });
    if let Some(why) = left {
        return Err(why.into());
    }
    crate::union_views::finish(&mut cx);
    cx.upcast_writes();
    if cx.checked_again(false).is_some() {
        return Err("another round".into());
    }
    let Ok(generated) = crate::generated::instances(&mut cx) else {
        return Err("generated code".into());
    };
    let (program, diags) = crate::timings::pass("kept: program built", || {
        crate::program::build_checked(cx, entry, generated, false)
    });
    match diags.len() > before {
        true => Err("it reports something".into()),
        false => Ok((program, diags)),
    }
}

#[cfg(test)]
mod tests {
    use super::{hash_and_files, hash_of, hash_of_module};
    use crate::SourceModule;
    use velt_syntax::ast::NodeId;

    #[test]
    fn a_hash_leaves_out_the_numbers_of_expressions_and_nothing_else() {
        assert_eq!(hash_of(&(NodeId(1), "a")), hash_of(&(NodeId(23), "a")));
        assert_ne!(hash_of(&(NodeId(1), "a")), hash_of(&(NodeId(1), "b")));
        // A string of that name hides nothing after it.
        assert_ne!(hash_of(&("NodeId", 1)), hash_of(&("NodeId", 2)));
        assert_ne!(hash_of(&"NodeId"), hash_of(&"NodeI"));
        assert_ne!(hash_of(&("NodeId", "(", 1)), hash_of(&("NodeId", "(", 2)));
        let at = velt_common::Span {
            file: velt_common::FileId(17),
            ..Default::default()
        };
        let places = (NodeId(3), Some(at), "FileId", 4);
        assert_eq!(hash_and_files(&places).1, [17]);
    }

    fn hash(src: &str) -> u64 {
        let file = velt_common::FileId(1);
        let (ast, diags) = velt_syntax::parse_file(file, src);
        assert!(diags.is_empty(), "{diags:?}");
        hash_of_module(&SourceModule {
            path: "main".into(),
            is_std: false,
            package: None,
            worker_class: Default::default(),
            extra: false,
            file,
            ast: ast.into(),
            imports: Default::default(),
            jsx_runtime: None,
            lazy_bodies: Default::default(),
        })
    }

    /// What a reload compares: a literal, a name, a type, and where each of them is.
    #[test]
    fn a_module_s_hash_tells_every_change_of_its_tree() {
        let base = "function f(a: number): number { return a + 1; }";
        let edits = [
            "function f(a: number): number { return a + 2; }",
            "function f(b: number): number { return b + 1; }",
            "function f(a: number): any    { return a + 1; }",
            "function f(a: number): number {  return a + 1;}",
            "function f(a: number): number { return a + 1; }\nf(1);",
        ];
        assert_eq!(hash(base), hash(base));
        let mut seen: Vec<u64> = edits.iter().map(|e| hash(e)).collect();
        seen.push(hash(base));
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), edits.len() + 1);
    }
}
