//! The texts of a class in its display: the name `x.constructor.name` gives and the text of
//! `Object.prototype.toString.call(x)`, each a static string's address, or 0. `anyClassText`
//! (`Intrinsic::AnyClassText`) reads one where a value's class is asked; 0 sends the reader to the
//! function with the dispatch over the program's classes (std/lang/hooks/class_object.velt).
//!
//! A class's texts are what that function's dispatch answers for it where the answer is a constant:
//! they are read from its body, so the two can't differ. A program without the function has none, nor
//! has a part compiled without the program's classes: its displays say 0, and the call answers.
//!
//! Nor has a `velt dev` version ([`Cx::no_texts`]): the first `x.constructor.name` of a program, the last one
//! taken out or a class that gets a tag of its own would be another table of every class, and a table that
//! changes restarts the program.

use rustc_hash::FxHashMap;

use velt_sema::hir::{self, AdtKind, DefId, TyId, TyKind};

use super::{TEXTS, TEXT_NAME};
use crate::lower::operand::proj;
use crate::lower::record;
use crate::lower::{cint, Cx, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, StaticId, Ty, STR_AGG};

/// Per class, the constant its dispatch gives for each text.
pub(in crate::lower) type ClassTexts = FxHashMap<DefId, [Option<String>; TEXTS]>;

/// The functions with the dispatch of each text. In a program with `Proxy` the second answers the
/// tags (a proxy's target's), and only one of the two is there.
const DISPATCHES: [(usize, &str); 3] = [
    (
        TEXT_NAME,
        velt_common::std_hook!(any_constructor_name_by_class),
    ),
    (
        super::TEXT_TAG,
        velt_common::std_hook!(any_instance_tag_by_class),
    ),
    (
        super::TEXT_TAG,
        velt_common::std_hook!(any_target_tag_by_class),
    ),
];

impl Cx<'_> {
    /// The texts of class `d`: its own or its nearest base's the dispatch has an arm for, as the
    /// dispatch finds them (the deepest first).
    pub(super) fn texts_of_class(&mut self, d: DefId) -> [Option<StaticId>; TEXTS] {
        let texts = match self.lay.class_texts.take() {
            Some(t) => t,
            None => record::table(|_| self.find_class_texts()),
        };
        let mut cur = Some(d);
        while let Some(c) = cur.filter(|c| !texts.contains_key(c)) {
            cur = self.class_base(c);
        }
        let found = cur.and_then(|c| texts.get(&c)).cloned();
        self.lay.class_texts = Some(texts);
        let found = found.unwrap_or_default();
        found.map(|t| t.map(|t| self.static_str_object(&t)))
    }

    /// Do the displays have no texts, whatever the program asks?
    fn no_texts(&self) -> bool {
        self.glue_slots.keep_all
    }

    fn find_class_texts(&self) -> ClassTexts {
        let mut out = ClassTexts::default();
        if self.no_texts() {
            return out;
        }
        for (text, hook) in DISPATCHES {
            let Some(d) = self.std_hook_live(hook) else {
                continue;
            };
            for arm in dispatch_of(&self.fn_def(d).body.block).unwrap_or_default() {
                if let hir::PatKind::InstanceOf(c) = arm.pat.kind {
                    let given = match &arm.body.kind {
                        hir::ExprKind::Lit(hir::Lit::Str(s)) => Some(s.clone()),
                        _ => None,
                    };
                    out.entry(c).or_default()[text] = given;
                }
            }
        }
        out
    }

    /// The display of the `any` table of `ty`, which is no class: no ids, and the name its values'
    /// constructor has (std/lang/hooks/any_object.velt `anyCtorName`) in a program that reads names.
    pub(in crate::lower) fn kind_display(&mut self, ty: TyId) -> StaticId {
        let name = match self.raw_kind(ty) {
            TyKind::Bool => "Boolean",
            TyKind::Int(_) | TyKind::Float(_) => "Number",
            TyKind::Str => "String",
            TyKind::Symbol => "Symbol",
            TyKind::Array(_) | TyKind::Tuple(_) => "Array",
            TyKind::Promise(..) => "Promise",
            TyKind::Adt(d, _)
                if matches!(self.hir.def(*d), hir::Def::Adt(a) if a.kind == AdtKind::Anon)
                    && !self.is_function_object(ty) =>
            {
                "Object"
            }
            _ => return self.empty_display(),
        };
        if self.no_texts() || self.std_hook_live(DISPATCHES[0].1).is_none() {
            return self.empty_display();
        }
        record::named("kind display", || record::Said::Text(name.into()));
        if let Some(&s) = self.lay.kind_displays.get(name) {
            return s;
        }
        let _apart = record::apart();
        let tag = match name {
            // A program may give an object a tag of its own.
            "Object" => None,
            _ if DISPATCHES[1..]
                .iter()
                .all(|(_, h)| self.std_hook_live(h).is_none()) =>
            {
                None
            }
            _ => Some(format!("[object {name}]")),
        };
        let texts = [Some(name.to_string()), tag];
        let texts = texts.map(|t| t.map(|t| self.static_str_object(&t)));
        let s = self.display_static(&[0], texts);
        self.lay.kind_displays.insert(name, s);
        s
    }
}

/// The arms of the dispatch over classes in `b`, a body that is one `return`: the innermost match.
fn dispatch_of(b: &hir::Block) -> Option<&[hir::Arm]> {
    let e = match (b.stmts.as_slice(), &b.value) {
        ([.., last], None) => match &last.kind {
            hir::StmtKind::Return(Some(e)) | hir::StmtKind::Expr(e) => e,
            _ => return None,
        },
        (_, Some(e)) => e,
        _ => return None,
    };
    let mut e = e;
    loop {
        e = match &e.kind {
            hir::ExprKind::Match { arms, .. } => {
                match arms
                    .iter()
                    .any(|a| matches!(a.pat.kind, hir::PatKind::InstanceOf(_)))
                {
                    true => return Some(arms),
                    false => &arms.first()?.body,
                }
            }
            hir::ExprKind::Block(b) => return dispatch_of(b),
            _ => return None,
        };
    }
}

impl FnLower<'_, '_> {
    /// `Intrinsic::AnyClassText(x, which)` of type `ty` (`string | undefined`): the text at `which`
    /// of the display of the class of what `x` holds, `undefined` where it has none.
    pub(in crate::lower) fn any_class_text(
        &mut self,
        x: &hir::Expr,
        which: &hir::Expr,
        ty: TyId,
    ) -> Operand {
        let (ty, t) = (self.sub(ty), self.sub(x.ty));
        let v = self.expr(x);
        let which = self.expr(which);
        let vt = self.cx.ty(ty);
        if self.dead() {
            return self.zero_value(vt);
        }
        let p = self.place_of(v, t);
        let display = self.class_word_of(&p, t, crate::lower::class_test::ClassWord::Display);
        let off = self.rvalue_temp(Ty::U64, Rvalue::Cast(which, Ty::U64));
        let off = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Mul, off, cint(8, Ty::U64)));
        let at = self.rvalue_temp(Ty::Ptr, Rvalue::Binary(BinOp::PtrAdd, display, off));
        let at = self.operand_place(at, Ty::Ptr);
        let text = Operand::Copy(proj(&at, Proj::Deref(Ty::Ptr)));
        let text = self.rvalue_temp(Ty::Ptr, Rvalue::Use(text));
        let out = self.temp(vt);
        let none = self.none_value(ty);
        self.assign(Place::local(out), Rvalue::Use(none));
        let has = Rvalue::Binary(BinOp::Ne, text.clone(), cint(0, Ty::Ptr));
        let has = self.rvalue_temp(Ty::Bool, has);
        let (yes, done) = (self.new_block(), self.new_block());
        self.branch(has, yes, done);
        self.switch_to(yes);
        let tp = self.operand_place(text, Ty::Ptr);
        // A static string: nothing counts it.
        let s = Operand::Copy(proj(&tp, Proj::Deref(Ty::Agg(STR_AGG))));
        let some = self.some_of(ty, s);
        self.assign(Place::local(out), Rvalue::Use(some));
        self.goto(done);
        self.switch_to(done);
        self.owned_result(Some(out), ty)
    }
}
