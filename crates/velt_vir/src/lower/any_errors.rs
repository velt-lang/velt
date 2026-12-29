//! The `TypeError`s of checked conversions out of `any` (any.rs): the expected type named as
//! TypeScript writes it, and what the value is instead.

use velt_sema::hir::{AdtKind, Def, DefId, LitValue, TyId, TyKind};

use super::any::{FOUND, TAG_FUNCTION, TAG_OBJECT};
use super::{cint, Cx, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Terminator, Ty};

/// Where a conversion out of `any` that fails goes (`cast_failed`, #4712).
#[derive(Clone, Default)]
pub(super) struct CastFail {
    /// The `any` the conversion owns, dropped before its error leaves.
    pub drop: Option<(Place, TyId)>,
    /// In `Glue::AnyUnboxTry`: where its message goes (any_unbox_slow.rs).
    pub msg: Option<Place>,
    /// In a slot of a write through `any` (any_set.rs): the status it returns with the message at
    /// `msg`, instead of `Glue::AnyUnboxTry`'s `false`.
    pub status: Option<i128>,
    /// In such a slot, `Glue::AnyUnboxTryWritten` or `AnyUnboxTryLazy`: a view the conversion makes converts its
    /// values when they are read, as without a `catch` (#5849), not all of them now.
    pub written: bool,
    /// The glue about to be called, or built, does one part of the conversion (any_view/walk.rs).
    pub part_call: Option<super::any_view::walk::ConvertedBy>,
    pub part: Option<super::any_view::walk::ConvertedBy>,
    /// While a call slot converts its arguments: what it owes where one doesn't convert.
    pub args: Option<ArgsLeft>,
    /// While the key of a lookup is converted (any_ready.rs `any_lookup`): the depth of its
    /// scopes and the block a key that doesn't convert goes to, with no error.
    pub miss: Option<(usize, vir::BlockId)>,
    /// The function's one `any` local a failed conversion's message is put in, and the block
    /// throwing it at each [`CastTry`]: one throw per `try`, not one per conversion site
    /// (`throw_cast_error`).
    pub slot: Option<vir::Local>,
    pub throws: Vec<(CastTry, vir::BlockId)>,
    /// While that block is lowered for one that leaves the function: where the site was, which
    /// the report of an uncaught error shows (errors.rs `fill_throw_loc`).
    pub loc: Option<vir::Local>,
    /// The message's text before it is boxed (a string local).
    pub text: Option<vir::Local>,
    /// The conversion being lowered: its scope depth, and the blocks its failures go to once
    /// made, one with the message's text and one with it boxed (one per conversion, not one per
    /// member it tries).
    pub site: Option<(usize, Option<vir::BlockId>, Option<vir::BlockId>)>,
}

/// Where a failed conversion's error goes: the outermost scope it leaves, and the handler of the
/// `try` around that, or `None` out of the function.
pub(super) type CastTry = (usize, Option<vir::BlockId>);

impl CastFail {
    /// Is no conversion being lowered that owes something when it fails?
    pub(super) fn idle(&self) -> bool {
        self.drop.is_none()
            && self.msg.is_none()
            && self.args.is_none()
            && self.miss.is_none()
            && self.site.is_none()
    }
}

/// The arguments of a call slot (any_ready.rs `any_method_params`) while one is converted.
#[derive(Clone)]
pub(super) struct ArgsLeft {
    pub argv: vir::Local,
    pub argc: vir::Local,
    /// The first one not taken yet.
    pub next: Operand,
    /// Those converted, with their types.
    pub done: Vec<(Place, TyId)>,
    /// The array of a rest parameter being filled, its element type and how many it has.
    pub rest: Option<(Place, TyId, Operand)>,
}

/// The message of a conversion that fails.
enum CastText {
    One(String),
    /// One for each tag (`FOUND`), and the tag of the value that doesn't convert.
    ByTag(Operand, Vec<String>),
}

/// The size of a string.
const TEXT: usize = 24;

impl Cx<'_> {
    /// The strings `texts`, one after the other.
    fn text_table(&mut self, texts: Vec<String>) -> vir::StaticId {
        if let Some(&id) = self.text_tables.get(&texts) {
            return id;
        }
        let mut bytes = vec![0u8; TEXT * texts.len()];
        let mut relocs = vec![];
        for (i, text) in texts.iter().enumerate() {
            let w1 = super::strings::str_w1(text).to_le_bytes();
            bytes[TEXT * i + 8..TEXT * i + 16].copy_from_slice(&w1);
            let text = self.static_bytes(text.as_bytes().to_vec(), 1);
            relocs.push(((TEXT * i) as u32, vir::Const::Static(text)));
        }
        let id = vir::StaticId(self.statics.len() as u32);
        self.statics.push(vir::StaticData {
            bytes,
            align: 8,
            relocs,
            ..Default::default()
        });
        self.text_tables.insert(texts, id);
        id
    }
}

/// How many types the name of one in a `TypeError` writes out. The text of aliases that name the
/// one before twice (`type C = (a: B, b: B) => B`) is twice as long at each step.
const MAX_NAMED: usize = 256;

/// The object types being written around a part of a type's name, and how many more types the
/// name may write out.
struct Open {
    types: Vec<DefId>,
    left: usize,
}

impl FnLower<'_, '_> {
    /// The name of `ty` in a `TypeError`, as TypeScript writes it (`Box<number>`,
    /// `(arg0: number) => string`, `{ n: number }`, a type alias's name).
    pub(super) fn any_target_name(&mut self, ty: TyId) -> String {
        let mut open = Open {
            types: vec![],
            left: MAX_NAMED,
        };
        self.ts_name(ty, &mut open)
    }

    /// [`any_target_name`](Self::any_target_name), inside the types of `open`: a type reaching
    /// itself through its fields is written `...` there, and so is what comes after
    /// [`MAX_NAMED`] types, as tsc cuts a type it cannot write out.
    fn ts_name(&mut self, ty: TyId, open: &mut Open) -> String {
        if let Some(n) = self.cx.hir.type_names().get(&ty) {
            return n.clone();
        }
        let Some(left) = open.left.checked_sub(1) else {
            return "...".to_string();
        };
        open.left = left;
        let list = |lw: &mut Self, ts: &[TyId], open: &mut Open| {
            let parts: Vec<String> = ts.iter().map(|t| lw.ts_name(*t, open)).collect();
            parts.join(", ")
        };
        match self.cx.kind(ty) {
            TyKind::Array(e) => {
                let e = self.ts_name(e, open);
                match e.contains(" | ") || e.contains("=>") {
                    true => format!("({e})[]"),
                    false => format!("{e}[]"),
                }
            }
            // `undefined` or `null` alone.
            TyKind::Option(x, n) if matches!(self.cx.kind(x), TyKind::Never) => match n {
                velt_sema::hir::Nothing::Both => "null | undefined".to_string(),
                n => n.word().to_string(),
            },
            TyKind::Option(x, n) => {
                let x = self.ts_name(x, open);
                match x.contains("=>") {
                    true => format!("({x}){}", n.suffix()),
                    false => format!("{x}{}", n.suffix()),
                }
            }
            TyKind::Tuple(ts) => format!("[{}]", list(self, &ts, open)),
            TyKind::Map(k, v) => format!("Map<{}>", list(self, &[k, v], open)),
            TyKind::Promise(t, _) => format!("Promise<{}>", self.ts_name(t, open)),
            TyKind::Unit => "void".to_string(),
            TyKind::Never => "never".to_string(),
            TyKind::Literal(v) => match v {
                LitValue::Str(s) => format!("{s:?}"),
                LitValue::Bool(b) => b.to_string(),
                LitValue::Int(it, i) => super::glue::int_literal_text(it, i),
                _ => self.cx.type_name(ty),
            },
            TyKind::FnPtr {
                params, ret, rest, ..
            } => {
                let last = params.len().saturating_sub(1);
                let ps: Vec<String> = (params.iter().enumerate())
                    .map(|(i, p)| {
                        let t = self.ts_name(*p, open);
                        match rest && i == last {
                            true => format!("...args: {t}"),
                            false => format!("arg{i}: {t}"),
                        }
                    })
                    .collect();
                format!("({}) => {}", ps.join(", "), self.ts_name(ret, open))
            }
            TyKind::Adt(d, args) if self.is_anon(d) => {
                if open.types.contains(&d) {
                    return "...".to_string();
                }
                open.types.push(d);
                let shown = self.object_type_name(d, &args, open);
                open.types.pop();
                shown
            }
            TyKind::Dyn(d, args) if self.literal_iface(d) => {
                if open.types.contains(&d) {
                    return "...".to_string();
                }
                open.types.push(d);
                let shown = self.literal_iface_name(d, &args, open);
                open.types.pop();
                shown
            }
            TyKind::Adt(_, args) | TyKind::Dyn(_, args) if !args.is_empty() => {
                let name = self.cx.type_name(ty);
                format!("{name}<{}>", list(self, &args, open))
            }
            _ => self.cx.type_name(ty),
        }
    }

    /// Is `d` an anonymous object type's definition?
    fn is_anon(&self, d: DefId) -> bool {
        matches!(self.cx.hir.def(d), Def::Adt(a) if a.kind == AdtKind::Anon)
    }

    /// An object type as TypeScript writes it (`{ n: number; tag?: string }`), its field types
    /// at the type arguments `args`.
    fn object_type_name(&mut self, d: DefId, args: &[TyId], open: &mut Open) -> String {
        let fields: Vec<(String, TyId, bool)> = self
            .cx
            .adt_def(d)
            .fields
            .iter()
            .map(|f| (f.name.clone(), f.ty, f.optional))
            .collect();
        let parts: Vec<String> = fields
            .into_iter()
            .map(|(name, t, optional)| {
                let t = match args.is_empty() {
                    true => t,
                    false => self.cx.subst(t, args),
                };
                let t = match (optional, self.cx.kind(t)) {
                    (true, TyKind::Option(x, _)) => x,
                    _ => t,
                };
                let q = if optional { "?" } else { "" };
                format!("{name}{q}: {}", self.ts_name(t, open))
            })
            .collect();
        match parts.is_empty() {
            true => "{}".to_string(),
            false => format!("{{ {} }}", parts.join("; ")),
        }
    }

    /// Is `d` the interface an object literal with methods implements (velt_sema
    /// `literal_iface.rs`), named by sema's display of its type (`{ n: f64; get(): f64 }`)?
    fn literal_iface(&self, d: DefId) -> bool {
        matches!(self.cx.hir.def(d), Def::Interface(i) if i.name.starts_with('{'))
    }

    /// An object literal's interface as TypeScript writes its type (`{ n: number; get():
    /// number }`): its fields at the type arguments `args`, then its methods as the literal's
    /// implementation declares them (a setter is shown by its getter's field).
    fn literal_iface_name(&mut self, d: DefId, args: &[TyId], open: &mut Open) -> String {
        let Def::Interface(i) = self.cx.hir.def(d) else {
            let t = self.cx.intern(TyKind::Dyn(d, args.to_vec()));
            return self.cx.type_name(t);
        };
        let fields: Vec<(String, TyId)> = i.fields.iter().map(|f| (f.name.clone(), f.ty)).collect();
        let methods: Vec<String> = i.methods.iter().map(|m| m.name.clone()).collect();
        let at = |lw: &mut Self, t: TyId| match args.is_empty() {
            true => t,
            false => lw.cx.subst(t, args),
        };
        let mut parts = vec![];
        for (name, t) in fields {
            let t = at(self, t);
            parts.push(format!("{name}: {}", self.ts_name(t, open)));
        }
        let imp = self
            .cx
            .hir
            .all_impls(crate::lower::record::never_kept(
                "the literal an interface was made for",
            ))
            .iter()
            .find(|m| m.iface == d && m.generics == 0);
        let defs = imp.map(|m| m.methods.clone()).unwrap_or_default();
        for (k, name) in methods.iter().enumerate() {
            // A setter is shown by its field; a slot the compiler adds (`<n>`, `#x`) by nothing.
            if name.starts_with("set ") || name.starts_with('<') || name.starts_with('#') {
                continue;
            }
            let sig = defs.get(k).and_then(|&f| match self.cx.hir.def(f) {
                Def::Fn(f) => {
                    let ps = f.params.iter().skip(1).map(|p| {
                        let n = f.body.locals[p.local.0 as usize].name.clone();
                        (n, p.ty)
                    });
                    Some((ps.collect::<Vec<_>>(), f.ret, f.is_async && !f.is_generator))
                }
                _ => None,
            });
            let Some((ps, ret, is_async)) = sig else {
                parts.push(format!("{name}(...args: any[]): any"));
                continue;
            };
            let ps: Vec<String> = (ps.into_iter())
                .map(|(n, t)| format!("{n}: {}", self.ts_name(t, open)))
                .collect();
            let ret = match (is_async, self.cx.kind(ret)) {
                // An async function's `ret` is what its promise resolves to.
                (true, k) if !matches!(k, TyKind::Promise(..)) => {
                    format!("Promise<{}>", self.ts_name(ret, open))
                }
                _ => self.ts_name(ret, open),
            };
            parts.push(format!("{name}({}): {ret}", ps.join(", ")));
        }
        match parts.is_empty() {
            true => "{}".to_string(),
            false => format!("{{ {} }}", parts.join("; ")),
        }
    }

    /// The `AnyTo` text being lowered, followed by `: ` (empty without one).
    pub(super) fn any_context_words(&self) -> String {
        self.any_context
            .as_ref()
            .map_or(String::new(), |c| format!("{c}: "))
    }

    /// [`any_type_error`](Self::any_type_error) for the `any` at `p` (of type `from`), which the
    /// conversion still owns: a `catch` that takes the error gets it with the `any` dropped (a
    /// string literal or enum member of an object being filled leaked it). A site of its own, as
    /// any_unbox_slow.rs `any_unbox_rest_here` makes: the blocks a site's failures share drop
    /// one `any`.
    pub(super) fn any_type_error_owning(&mut self, p: &Place, from: TyId, ty: TyId) {
        let desc = Operand::Copy(super::operand::proj(p, vir::Proj::Field(1)));
        let outer = self.cast_fail.drop.replace((p.clone(), from));
        let site = self.cast_fail.site.replace((self.scopes.len(), None, None));
        self.any_type_error(desc, ty);
        self.cast_fail.drop = outer;
        self.cast_fail.site = site;
    }

    /// Stop with `TypeError: the value is not <ty> (it is <found>)`, after the `AnyTo` text
    /// being lowered when there is one.
    pub(super) fn any_type_error(&mut self, desc: Operand, ty: TyId) {
        if self.cast_missed() {
            return;
        }
        let want = self.any_target_name(ty);
        let an = article_of(&want);
        // A value of the expected generic class (or an array) with other type arguments is
        // named as one: "it is a Map", "it is an array".
        let (same_id, same_name) = match self.cx.kind(ty) {
            TyKind::Array(_) => (Some(super::any_set_site::ARRAY_ID), "an array".to_string()),
            TyKind::Adt(d, args)
                if self.cx.is_class(ty) && !args.is_empty() && !self.cx.has_header(d) =>
            {
                let name = self.cx.type_name(ty);
                (
                    Some(self.cx.class_id(d)),
                    format!("{} {name}", article(&name)),
                )
            }
            _ => (None, String::new()),
        };
        let tag = self.any_tag_of(desc.clone());
        let table = self.texts_from_table();
        if let (Some(id), true) = (same_id, table) {
            let object = cint(TAG_OBJECT as i128, Ty::U64);
            let is = Rvalue::Binary(BinOp::Eq, tag.clone(), object);
            let is = self.rvalue_temp(Ty::Bool, is);
            let (object, other) = (self.new_block(), self.new_block());
            self.branch(is, object, other);
            self.switch_to(object);
            let yes = self.new_block();
            let have = self.vtable_class_id(desc.clone());
            let want_id = cint(id as i128, Ty::U64);
            let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, have, want_id));
            self.branch(same, yes, other);
            self.switch_to(yes);
            let words = self.any_context_words();
            self.cast_failed(&format!(
                "{words}the value is not {an} {want} (it is {same_name})"
            ));
            self.switch_to(other);
        }
        if table {
            let msgs = (0..FOUND.len())
                .map(|k| self.misfit_text(k, ty, &want))
                .collect();
            return self.cast_failed_text(CastText::ByTag(tag, msgs));
        }
        let blocks: Vec<_> = (0..FOUND.len()).map(|_| self.new_block()).collect();
        let cases = blocks
            .iter()
            .enumerate()
            .map(|(k, b)| (k as i128, *b))
            .collect();
        self.terminate(Terminator::Switch {
            value: tag,
            cases,
            default: blocks[TAG_OBJECT as usize],
        });
        for (k, b) in blocks.into_iter().enumerate() {
            self.switch_to(b);
            if let (Some(id), true) = (same_id, k == TAG_OBJECT as usize) {
                let (yes, no) = (self.new_block(), self.new_block());
                let have = self.vtable_class_id(desc.clone());
                let want_id = cint(id as i128, Ty::U64);
                let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, have, want_id));
                self.branch(same, yes, no);
                self.switch_to(yes);
                let words = self.any_context_words();
                self.cast_failed(&format!(
                    "{words}the value is not {an} {want} (it is {same_name})"
                ));
                self.switch_to(no);
            }
            let msg = self.misfit_text(k, ty, &want);
            self.cast_failed(&msg);
        }
    }

    /// What the `TypeError` of a value with tag `k` says, which is no `ty` (named `want`).
    fn misfit_text(&mut self, k: usize, ty: TyId, want: &str) -> String {
        let (words, an) = (self.any_context_words(), article_of(want));
        let mut msg = format!("{words}the value is not {an} {want} (it is {})", FOUND[k]);
        if let (true, Some(e)) = (k == TAG_FUNCTION as usize, self.fn_errors_name(ty)) {
            // The two may differ in what they throw alone, which neither name says.
            msg = format!("{words}the value is not {an} {want} throws {e} (it is a function of other parameter or result types, or one that throws something else)");
        }
        if k == TAG_OBJECT as usize && self.prelude_record(ty).is_some() {
            // Node reads any object as a record; Velt's objects of a fixed shape are not one.
            msg.push_str(": only a Record converts to a Record (an object of a fixed shape does not yet, #1219)");
        }
        if self.field_write && self.of_literals(ty) {
            // A field an object literal gave one value for good (`{ st: "off" }` as a member of a
            // union): it has no room for another.
            msg.push_str(". The object was made with a field for that alone: give it a type whose field takes both, or make a new object");
        }
        msg
    }

    /// Is the message of a conversion that fails here a text that [`Self::cast_failed_text`] can
    /// read from a table: given back, put in the function's one message, or the program's last?
    fn texts_from_table(&mut self) -> bool {
        self.cast_fail.msg.is_some()
            || !self.routes_type_error()
            || self.cast_error_slot().is_some()
    }

    /// What the function type `ty` throws, as its `throws` clause names it (`never`: nothing).
    fn fn_errors_name(&mut self, ty: TyId) -> Option<String> {
        match self.cx.kind(ty) {
            TyKind::FnPtr { throws, .. } => Some(self.any_target_name(throws)),
            _ => None,
        }
    }

    /// Does a conversion's `TypeError` here go somewhere other than the program's end: a `catch`
    /// of this function, or (in `Glue::AnyUnboxTry`) the caller, which throws it to its own?
    pub(super) fn cast_error_caught(&mut self) -> bool {
        self.cast_fail.miss.is_some() || self.cast_fail.msg.is_some() || self.routes_type_error()
    }

    /// Does a conversion here convert every value of a view it makes, for whoever takes its
    /// `TypeError` (`cast_error_caught`)? Not where the error leaves the function: that reads the
    /// whole of what the view is of, and runs its traps, for each function the value goes through.
    /// The view converts its values when they are read then.
    pub(super) fn checks_views(&mut self) -> bool {
        !self.cast_fail.written && self.cast_error_taken()
    }

    /// Is a conversion's `TypeError` taken here: by a `catch` around it in this function, or by who
    /// asked for the conversion ([`cast_error_caught`](Self::cast_error_caught) but for an error
    /// that leaves the function)?
    pub(super) fn cast_error_taken(&mut self) -> bool {
        let asked = self.cast_fail.miss.is_some() || self.cast_fail.msg.is_some();
        asked || self.in_try() && self.routes_type_error()
    }

    /// A failed conversion of a lookup's key (`cast_fail.miss`): what the conversion owes goes,
    /// then on to the block of a key that isn't there. Returns whether this is one; it then ends
    /// the block.
    pub(super) fn cast_missed(&mut self) -> bool {
        let Some((depth, miss)) = self.cast_fail.miss else {
            return false;
        };
        if let Some((p, t)) = self.cast_fail.drop.clone() {
            self.drop_glue(p, t);
        }
        self.emit_drops_from(depth);
        self.goto(miss);
        true
    }

    /// The return of a failed conversion whose message is at `cast_fail.msg`: the status of the
    /// slot it is in, or `Glue::AnyUnboxTry`'s `false`. Ends the block.
    pub(super) fn cast_returned(&mut self) {
        match self.cast_fail.status {
            Some(s) => {
                if let Some(a) = self.cast_fail.args.clone() {
                    self.drop_args_left(a);
                }
                self.emit_drops_from(0);
                self.ret_status(s);
            }
            None => self.emit_return(Some(Operand::Const(vir::Const::Bool(false), Ty::Bool))),
        }
    }

    /// The arguments of a call slot that goes back uncalled: those converted and those not taken.
    fn drop_args_left(&mut self, a: ArgsLeft) {
        for (p, t) in a.done {
            self.drop_glue(p, t);
        }
        if let Some((arr, elem, filled)) = a.rest {
            let len = super::operand::proj(&arr, vir::Proj::Field(1));
            self.assign(len, Rvalue::Use(filled));
            self.drop_array(&arr, elem);
        }
        self.any_drop_args_from(a.argv, a.next, a.argc);
    }

    /// `convert`, a call slot's conversion of the arguments `argv..argc` (any_ready.rs). In a
    /// program that takes refused writes, one that doesn't convert leaves the slot as
    /// `ST_REFUSED`, the message of its `TypeError` in the `any` at `out` (#6622).
    pub(super) fn refusing_args<T>(
        &mut self,
        (argv, argc): (vir::Local, vir::Local),
        out: &Place,
        convert: impl FnOnce(&mut Self) -> T,
    ) -> T {
        // A lookup's key that doesn't convert is one that isn't there (`any_lookup`).
        if !self.cx.hir.refusals_caught() || self.cast_fail.miss.is_some() {
            return convert(self);
        }
        let fail = CastFail {
            msg: Some(out.clone()),
            status: Some(super::any_set::ST_REFUSED),
            written: true,
            args: Some(ArgsLeft {
                argv,
                argc,
                next: cint(0, Ty::U64),
                done: vec![],
                rest: None,
            }),
            ..Default::default()
        };
        let outer = std::mem::replace(&mut self.cast_fail, fail);
        let args = convert(self);
        self.cast_fail = outer;
        args
    }

    /// The argument before `next` is converted now: what is owed where it doesn't convert is as
    /// `left` changes it, and its failures share their end.
    pub(super) fn converting_arg(&mut self, next: Operand, left: impl FnOnce(&mut ArgsLeft)) {
        let site = (self.scopes.len(), None, None);
        if let Some(a) = &mut self.cast_fail.args {
            a.next = next;
            left(a);
            self.cast_fail.site = Some(site);
        }
    }

    /// [`cast_failed`](Self::cast_failed) where [`cast_error_caught`](Self::cast_error_caught),
    /// with a message made at run time, held as a string in the `any` at `msg` (owned, moved
    /// here): given back by `Glue::AnyUnboxTry`, or thrown to the `catch`. Ends the block.
    pub(super) fn cast_failed_with(&mut self, msg: Place) {
        if self.cast_fail.miss.is_some() {
            let any = self.cx.any_ty();
            self.drop_glue(msg, any);
            self.cast_missed();
            return;
        }
        if let Some((p, t)) = self.cast_fail.drop.clone() {
            self.drop_glue(p, t);
        }
        if let Some(out) = self.cast_fail.msg.clone() {
            self.assign(out, Rvalue::Use(Operand::Copy(msg)));
            return self.cast_returned();
        }
        if !self.throw_type_error_text(msg) {
            // No `catch` takes it after all (no TypeError class loaded): the program stops.
            self.uncaught_type_error("an element of the array is not of its element type");
        }
    }

    /// A conversion out of `any` that fails with `TypeError: <msg>`: thrown to a `catch` of this
    /// function that takes it (any_not_fn.rs `throw_type_error`; sema counts the conversion as a
    /// fault of its `try`, #4712), else the program stops with it as before. Ends the block.
    pub(super) fn cast_failed(&mut self, msg: &str) {
        self.cast_failed_text(CastText::One(msg.to_string()));
    }

    fn cast_failed_text(&mut self, msg: CastText) {
        if self.cast_missed() {
            return;
        }
        // `Glue::AnyUnboxTry`: the message goes to the caller, which throws it.
        if let Some(out) = self.cast_fail.msg.clone() {
            return self.cast_failed_shared(msg, out, None);
        }
        if !self.routes_type_error() {
            match msg {
                CastText::One(msg) => self.uncaught_type_error(&msg),
                CastText::ByTag(tag, msgs) => {
                    let words = |m: &String| super::srcloc::panic_words(&format!("TypeError: {m}"));
                    let msgs = msgs.iter().map(words).collect();
                    let text = self.text_by_tag(tag, msgs);
                    let at = self.operand_addr(text, Ty::Agg(vir::STR_AGG));
                    self.uncaught_type_error_at(at);
                }
            }
            return;
        }
        if let Some((slot, at)) = self.cast_error_slot() {
            return self.cast_failed_shared(msg, slot, Some(at));
        }
        // The `any` the conversion took goes before the error leaves.
        if let Some((p, t)) = self.cast_fail.drop.clone() {
            self.drop_glue(p, t);
        }
        let CastText::One(msg) = msg else {
            super::ice("a table of messages where each is thrown on its own")
        };
        self.throw_type_error(&msg);
    }

    /// The text of `msgs` for the tag `tag` of a value.
    fn text_by_tag(&mut self, tag: Operand, msgs: Vec<String>) -> Operand {
        let table = Operand::Const(vir::Const::Static(self.cx.text_table(msgs)), Ty::Ptr);
        let size = cint(TEXT as i128, Ty::U64);
        let at = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Mul, tag, size));
        let at = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, table, at));
        let text = Ty::Agg(vir::STR_AGG);
        let place = self.operand_place(at, Ty::Ptr);
        let place = super::operand::proj(&place, vir::Proj::Deref(text));
        self.rvalue_temp(text, Rvalue::Use(Operand::Copy(place)))
    }

    /// `cast_failed` where its end is shared: the message is set here, and the conversion's one
    /// failure block drops its `any`, boxes the message at `slot` and goes on to the throw of the
    /// `try` at `at` (`cast_error_slot`), or in `Glue::AnyUnboxTry` (no `at`) back to the caller:
    /// one such end per conversion, not one per kind of value it refuses. Ends the block.
    fn cast_failed_shared(&mut self, msg: CastText, slot: Place, at: Option<CastTry>) {
        let str_ty = self.cx.intern(TyKind::Str);
        let text = match self.cast_fail.text {
            Some(l) => l,
            None => {
                let vt = self.cx.ty(str_ty);
                let l = self.temp(vt);
                self.cast_fail.text = Some(l);
                l
            }
        };
        let lit = match msg {
            CastText::One(msg) => self.str_lit(&msg),
            CastText::ByTag(tag, msgs) => self.text_by_tag(tag, msgs),
        };
        self.assign(Place::local(text), Rvalue::Use(lit));
        let fail = |lw: &mut Self| {
            if let Some((p, t)) = lw.cast_fail.drop.clone() {
                lw.drop_glue(p, t);
            }
            lw.any_box_into(Operand::Copy(Place::local(text)), str_ty, &slot);
            match at {
                Some(at) => lw.cast_failed_boxed(slot.clone(), at),
                None => lw.cast_returned(),
            }
        };
        let Some((base, known, boxed)) = self.cast_fail.site else {
            return fail(self);
        };
        // What this member's way made inside the conversion goes here; the block leaves the
        // rest.
        self.emit_drops_from(base);
        if let Some(b) = known {
            return self.goto(b);
        }
        let b = self.new_block();
        self.cast_fail.site = Some((base, Some(b), boxed));
        self.goto(b);
        let inner = self.scopes.split_off(base);
        self.switch_to(b);
        fail(self);
        self.scopes.extend(inner);
    }

    /// A failed conversion whose message is boxed at `slot` already (`Glue::AnyUnboxTry`'s), to
    /// the `try` at `at`: through the conversion's one block for it, where there is one. Ends
    /// the block.
    pub(super) fn cast_failed_boxed(&mut self, slot: Place, at: CastTry) {
        let Some((base, text, known)) = self.cast_fail.site else {
            return self.throw_cast_error(slot, at);
        };
        self.emit_drops_from(base);
        if let Some(b) = known {
            return self.goto(b);
        }
        let b = self.new_block();
        self.cast_fail.site = Some((base, text, Some(b)));
        self.goto(b);
        let inner = self.scopes.split_off(base);
        self.switch_to(b);
        self.throw_cast_error(slot, at);
        self.scopes.extend(inner);
    }

    /// Where a failed conversion here puts its message (an `any` holding a string) for
    /// [`throw_cast_error`](Self::throw_cast_error), and where it goes; `None` where it throws on its own (a `finally` block's edge in between, or
    /// no std hook to throw with).
    pub(super) fn cast_error_slot(&mut self) -> Option<(Place, CastTry)> {
        if !self.throws_type_error_text() {
            return None;
        }
        let n = self.scopes.len();
        let found = (0..n)
            .rev()
            .filter(|i| !self.left_by_edge(*i))
            .find_map(|i| match self.scopes[i].kind {
                super::ScopeKind::Try { handler, .. } => Some(Some((i + 1, Some(handler)))),
                super::ScopeKind::Uncaught | super::ScopeKind::CatchesNothing => Some(None),
                _ => None,
            });
        // (`type_error_routed` found that it leaves the function.)
        let at: CastTry = found.unwrap_or(Some((0, None)))?;
        if (at.0..n).any(|j| self.left_by_edge(j)) {
            return None;
        }
        let slot = match self.cast_fail.slot {
            Some(l) => l,
            None => {
                let any = self.cx.any_ty();
                let avt = self.cx.ty(any);
                let l = self.temp(avt);
                self.cast_fail.slot = Some(l);
                l
            }
        };
        Some((Place::local(slot), at))
    }

    /// The `TypeError` of the message at `slot` (`cast_error_slot`) thrown to the `try` at `at`, or
    /// out of the function: this site's scopes inside it are left here, and one block per `try`
    /// throws it, so a function with many conversions has one throw for each (#4712). Ends the
    /// block.
    pub(super) fn throw_cast_error(&mut self, slot: Place, at: CastTry) {
        let (from, handler) = at;
        let carried = super::drops::Carried {
            place: slot.clone(),
            ty: self.cx.any_ty(),
            tag: None,
            error: true,
        };
        self.emit_exit(from, Some(carried));
        if handler.is_none() {
            self.record_throw_loc();
        }
        let known = (self.cast_fail.throws.iter()).find(|t| t.0 == at);
        if let Some(&(_, b)) = known {
            return self.goto(b);
        }
        let b = self.new_block();
        self.cast_fail.throws.push((at, b));
        self.goto(b);
        let inner = self.scopes.split_off(from);
        self.switch_to(b);
        if handler.is_none() {
            self.cast_fail.loc = self.hold_throw_loc();
        }
        self.throw_type_error_text(slot);
        self.cast_fail.loc = None;
        self.scopes.extend(inner);
    }
}

/// The words before the type name `want` in a `TypeError`: its article, or "an object" before
/// an object type ("an object { n: number }").
pub(super) fn article_of(want: &str) -> &'static str {
    match want.starts_with('{') {
        true => "an object",
        false => article(want),
    }
}

/// The indefinite article before `word` ("an Animal", "a Map").
fn article(word: &str) -> &'static str {
    match word.chars().next().map(|c| c.to_ascii_lowercase()) {
        Some('a' | 'e' | 'i' | 'o' | 'u') => "an",
        _ => "a",
    }
}
