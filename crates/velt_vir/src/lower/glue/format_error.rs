//! An error as `console.log` prints it, Node's form without the call places (#4598): the first
//! line of its stack, then what it has besides in braces, `Coded [Error]: boom { code: 7,
//! [cause]: … }`. std's inspect_error.velt writes the first line and the cause, checked only where
//! live code prints a value that may hold an error (velt_sema `live_errors.rs`); elsewhere an
//! error's format function, which nothing calls then, is any other object's.

use velt_sema::hir::{TyId, TyKind};

use crate::lower::hook_calls::{self as hooks, ty, HookTy};
use crate::lower::{cint, FnLower, ScopeKind};
use crate::vir::{self, BinOp, BlockId, Const, Operand, Place, Rvalue, Ty};

/// std's class whose errors show the ones they are made of, and the field that holds them.
const AGGREGATE: &str = velt_common::std_item!(lang_promise_aggregate_error, "AggregateError");
const ERRORS: &str = "#errors";

/// The names of an error's properties that its first line shows: Node leaves out an own one the
/// stack has in it.
const IN_HEAD: [&str; 3] = ["name", "message", "stack"];

/// An error being printed: its object, its class, and what was found of it.
struct Printed<'a> {
    buf: &'a Operand,
    place: &'a Place,
    ty: TyId,
    /// The class's name, as Node's first line and `[Name]` past the depth limit have it.
    class: String,
    /// The fields shown, each with whether it may be absent.
    fields: Vec<((u32, String, TyId), bool)>,
    /// The field with an `AggregateError`'s errors.
    errors: Option<(u32, TyId)>,
    /// Bool: has it a cause to show? None where no error of the program has.
    cause: Option<Operand>,
}

impl FnLower<'_, '_> {
    /// Prints the `ty` object at `place` as an error, if it is one and the program has what that
    /// takes checked: whether it did.
    pub(super) fn format_error(
        &mut self,
        buf: &Operand,
        place: &Place,
        ty: TyId,
        depth: &Operand,
    ) -> bool {
        if self.error_root(ty).is_none() || !self.prints_errors() {
            return false;
        }
        let shown: Vec<_> = (self.shown_fields(ty).into_iter())
            .filter(|(_, n, _)| !IN_HEAD.contains(&n.as_str()))
            .collect();
        for (_, n, t) in &shown {
            self.check_void_field(n, *t);
        }
        let optional = self.optional_fields(ty, &shown);
        // A class's own `cause` shows as the field it is.
        let own_cause = shown.iter().any(|(_, n, _)| n == "cause");
        let e = Printed {
            buf,
            place,
            ty,
            class: self.error_shown_class(ty),
            fields: shown.into_iter().zip(optional).collect(),
            errors: self.aggregate_errors(ty),
            cause: (!own_cause).then(|| self.error_has_cause(place)).flatten(),
        };
        let always = e.errors.is_some() || e.fields.iter().any(|(_, optional)| !optional);
        let done = self.new_block();
        if !always {
            let more = self.new_block();
            self.error_shows_more(&e, depth, more);
            // One with nothing else to show is its first line at any depth.
            self.push_error_head(&e);
            self.goto(done);
            self.switch_to(more);
        }
        let cut = format!("[{}]", e.class);
        let obj = Operand::Copy(place.clone());
        self.format_opened(buf, &cut, Some(obj), depth, |lw, child| {
            lw.push_error_head(&e);
            lw.push_error_entries(&e, &child);
        });
        self.goto(done);
        self.switch_to(done);
        true
    }

    /// Are the hooks that print an error checked?
    fn prints_errors(&self) -> bool {
        const HEAD: &str = velt_common::std_hook!(inspect_error_head);
        self.cx.std_hook_live(HEAD).is_some()
    }

    /// The field of the errors an `AggregateError` is made of, when `ty` is that class or extends
    /// it (a base class's fields come first in every subclass).
    fn aggregate_errors(&mut self, ty: TyId) -> Option<(u32, TyId)> {
        let mut class = ty;
        loop {
            let TyKind::Adt(d, args) = self.cx.kind(class) else {
                return None;
            };
            let def = self.cx.adt_def(d);
            if def.name == AGGREGATE {
                let i = def.fields.iter().position(|f| f.name == ERRORS)?;
                return Some((i as u32, self.cx.member_ty(ty, i as u32)));
            }
            class = self.cx.subst(def.base?, &args);
        }
    }

    /// Has the error at `place` a cause to show (a Bool operand)?
    fn error_has_cause(&mut self, place: &Place) -> Option<Operand> {
        let e = ty::Error::arg(Operand::Copy(place.clone()));
        let has = hooks::inspect_error_has_cause(self, e)?;
        Some(self.inspect_user_code(|lw| has.emit(lw).op()))
    }

    /// On to `more` when the error, of a class whose fields may all be absent, has anything to
    /// show after its first line, else on in the current block. At `%o`'s depth it always has.
    fn error_shows_more(&mut self, e: &Printed<'_>, depth: &Operand, more: BlockId) {
        let mut tests = vec![];
        if self.hidden_on() {
            tests.push(self.hidden_depth(depth));
        }
        tests.extend(e.cause.clone());
        tests.extend(self.has_extras(e.place, e.ty));
        for ((index, _, t), _) in &e.fields {
            let fp = self.field_place(e.place, e.ty, *index);
            tests.push(self.field_present(&fp, e.ty, *index, *t));
        }
        for test in tests {
            let next = self.new_block();
            self.branch(test, more, next);
            self.switch_to(next);
        }
    }

    /// The first line, kept as one piece when the value is broken across lines (a message may hold
    /// anything), its own line breaks indented as Node indents a stack's.
    fn push_error_head(&mut self, e: &Printed<'_>) {
        let start = self.builder_len(e.buf);
        self.push_scope(ScopeKind::Block);
        let class = self.str_lit(&e.class);
        let class = self.operand_addr(class, Ty::Agg(vir::STR_AGG));
        let obj = ty::Error::arg(Operand::Copy(e.place.clone()));
        let head = hooks::inspect_error_head(self, obj, ty::Str::arg(class));
        // `name`, `message` and `stack` may be getters of the program's.
        let text = head.map(|h| self.inspect_user_code(|lw| h.emit(lw).place()));
        if let Some(text) = text {
            let a = self.addr(text.clone());
            self.push_str(e.buf, a);
            let str_ty = self.cx.str_ty();
            self.drop_glue(text, str_ty);
        }
        self.pop_scope();
        let (b, at) = (ty::Str::arg(e.buf.clone()), ty::U64::arg(start));
        if let Some(atom) = hooks::inspect_error_atom(self, b, at) {
            _ = atom.emit(self);
        }
    }

    /// ` { ` and what the error has besides its first line, in Node's order: its hidden
    /// properties at `%o`'s depth, its fields, `[cause]` and `[errors]`, which are hidden ones too
    /// and come before the fields there; ` }`.
    fn push_error_entries(&mut self, e: &Printed<'_>, child: &Operand) {
        let written = self.temp(Ty::Bool);
        self.set_written(written, false);
        let shown_after = self.temp(Ty::Bool);
        self.set_written(shown_after, true);
        if self.hidden_on() {
            let (hidden_bb, on) = (self.new_block(), self.new_block());
            let hidden = self.hidden_depth(child);
            self.branch(hidden, hidden_bb, on);
            self.switch_to(hidden_bb);
            self.push_text(e.buf, " { ");
            let obj = ty::Error::arg(Operand::Copy(e.place.clone()));
            if let Some(h) = hooks::inspect_error_hidden(self, ty::Str::arg(e.buf.clone()), obj) {
                self.inspect_user_code(|lw| _ = h.emit(lw));
            }
            self.set_written(written, true);
            self.set_written(shown_after, false);
            self.push_error_hidden_entries(e, child, written);
            self.goto(on);
            self.switch_to(on);
        }
        self.push_error_fields(e, child, written);
        self.push_error_added(e, child, written);
        let (after_bb, done) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(Place::local(shown_after)), after_bb, done);
        self.switch_to(after_bb);
        self.push_error_hidden_entries(e, child, written);
        self.goto(done);
        self.switch_to(done);
        self.push_hidden_accessors(e.buf, e.ty, child, ", ");
        if self.cx.extras_slot(e.ty).is_none() {
            return self.push_text(e.buf, " }");
        }
        // The fields added to it may all be deleted again.
        let (close, end) = (self.new_block(), self.new_block());
        self.branch(Operand::Copy(Place::local(written)), close, end);
        self.switch_to(close);
        self.push_text(e.buf, " }");
        self.goto(end);
        self.switch_to(end);
    }

    /// The fields the program added to the error (extra_keys.rs).
    fn push_error_added(&mut self, e: &Printed<'_>, child: &Operand, written: vir::Local) {
        if self.cx.extras_slot(e.ty).is_none() {
            return;
        }
        let some = Operand::Copy(Place::local(written));
        let some = self.rvalue_temp(Ty::U32, Rvalue::Cast(some, Ty::U32));
        let two = cint(2, Ty::U32);
        let before = self.rvalue_temp(Ty::U32, Rvalue::Binary(BinOp::Sub, two, some));
        let start = self.builder_len(e.buf);
        // (Its own are shown already, or in the first line.)
        let own: Vec<String> = match self.cx.kind(e.ty) {
            TyKind::Adt(d, _) => (self.cx.adt_def(d).fields.iter())
                .map(|f| f.name.clone())
                .collect(),
            _ => vec![],
        };
        self.format_added(e.buf, (before, &own), (e.place, e.ty), child);
        let end = self.builder_len(e.buf);
        let grew = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, start, end));
        let (yes, done) = (self.new_block(), self.new_block());
        self.branch(grew, yes, done);
        self.switch_to(yes);
        self.set_written(written, true);
        self.goto(done);
        self.switch_to(done);
    }

    /// The error's own fields.
    fn push_error_fields(&mut self, e: &Printed<'_>, child: &Operand, written: vir::Local) {
        let items: Vec<_> = e.fields.iter().map(|f| (f.0 .0, f)).collect();
        self.each_key_in_order(e.place, e.ty, &items, |lw, ((index, n, t), optional)| {
            let skip = lw.new_block();
            if *optional {
                let fp = lw.field_place(e.place, e.ty, *index);
                let present = lw.field_present(&fp, e.ty, *index, *t);
                let print = lw.new_block();
                lw.branch(present, print, skip);
                lw.switch_to(print);
            }
            lw.push_error_separator(e.buf, written);
            lw.push_key(e.buf, "", n);
            lw.format_field(e.buf, (e.place, e.ty), (*index, n, *t), child);
            lw.goto(skip);
            lw.switch_to(skip);
        });
    }

    /// `[cause]: …` when it has one, and an `AggregateError`'s `[errors]: [ … ]`.
    fn push_error_hidden_entries(&mut self, e: &Printed<'_>, child: &Operand, written: vir::Local) {
        if let Some(has) = &e.cause {
            let (cause_bb, done) = (self.new_block(), self.new_block());
            self.branch(has.clone(), cause_bb, done);
            self.switch_to(cause_bb);
            self.push_error_separator(e.buf, written);
            let (b, obj) = (
                ty::Str::arg(e.buf.clone()),
                ty::Error::arg(Operand::Copy(e.place.clone())),
            );
            if let Some(h) = hooks::inspect_error_cause(self, b, obj, ty::U32::arg(child.clone())) {
                _ = h.emit(self);
            }
            self.goto(done);
            self.switch_to(done);
        }
        if let Some((index, t)) = e.errors {
            self.push_error_separator(e.buf, written);
            self.push_text(e.buf, "[errors]: ");
            let errors = self.field_place(e.place, e.ty, index);
            self.format_nested(e.buf, &errors, t, child);
        }
    }

    /// Before an entry: ` { `, or `, ` when one was written.
    fn push_error_separator(&mut self, buf: &Operand, written: vir::Local) {
        let (first, rest, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(Operand::Copy(Place::local(written)), rest, first);
        self.switch_to(first);
        self.push_text(buf, " { ");
        self.set_written(written, true);
        self.goto(done);
        self.switch_to(rest);
        self.push_text(buf, ", ");
        self.goto(done);
        self.switch_to(done);
    }

    fn set_written(&mut self, written: vir::Local, to: bool) {
        let to = Operand::Const(Const::Bool(to), Ty::Bool);
        self.assign(Place::local(written), Rvalue::Use(to));
    }
}
