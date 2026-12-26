//! What `console.log` prints for a class object that has an `[INSPECT]()` method, as Node prints
//! a custom inspect: a string result as it is, std's `NativeInspect` and `NamedInspect` texts,
//! an array, or a typed array's `TypedInspect` (with `%o`'s hidden entries), after the name and
//! its length, a map's or a set's iterator by its tag
//! (`format_iterator.rs`), and any other value after a name: the object's own class, or for the
//! classes of [`FIXED_NAMES`] the std class's.

use velt_sema::hir::{DefId, TyId, TyKind};

use crate::lower::hook_calls::{self as hooks, ty, HookTy};
use crate::lower::operand::proj;
use crate::lower::{cint, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

/// The std classes Node prints under a fixed name, whatever the object's class: undici's and
/// Node's own inspects write `Headers`, `Request`, `Response`, `FormData`, `Blob` and `File`
/// themselves, where the other classes' write `this.constructor.name`.
const FIXED_NAMES: [&str; 6] = [
    concat!(velt_common::std_dir!(net_http_fetch), "headers::Headers"),
    concat!(velt_common::std_dir!(net_http_fetch), "request::Request"),
    concat!(velt_common::std_dir!(net_http_fetch), "response::Response"),
    concat!(velt_common::std_dir!(net_http_fetch), "form::FormData"),
    concat!(velt_common::std_dir!(net_http_fetch), "blob::Blob"),
    concat!(velt_common::std_dir!(net_http_fetch), "file::File"),
];

impl FnLower<'_, '_> {
    /// Print the class object `obj` through its `[INSPECT]()` method `m`, as Node prints a custom
    /// inspect: a string result raw, any other value after the class name, at the object's depth
    /// (`Headers { a: '1' }`).
    pub(super) fn format_inspect(
        &mut self,
        buf: &Operand,
        obj: Operand,
        ty: TyId,
        m: DefId,
        depth: &Operand,
    ) {
        let (res, rty) = self.inspect_user_code(|lw| lw.call_hook(m, obj, ty, None));
        let (name, base) = self.inspect_name(ty, m);
        if let Some(kind) = self.std_iterator_inspect(m) {
            self.format_std_iterator(buf, &res, rty, kind, depth);
        } else if self.is_thrown_value(m) {
            // What was thrown, as if it stood here: a string raw where it is printed itself, and
            // quoted in an object.
            let (top_bb, nested_bb, done) = (self.new_block(), self.new_block(), self.new_block());
            let top = Rvalue::Binary(BinOp::Eq, depth.clone(), super::format::top_depth());
            let top = self.rvalue_temp(Ty::Bool, top);
            self.branch(top, top_bb, nested_bb);
            self.switch_to(top_bb);
            self.log_top(buf, &res, rty);
            self.goto(done);
            self.switch_to(nested_bb);
            self.format_nested(buf, &res, rty, depth);
            self.goto(done);
            self.switch_to(done);
        } else if matches!(self.cx.kind(rty), TyKind::Str) {
            self.push_inspect_text(buf, &res);
        } else if self.is_named_inspect(rty) {
            // What Node prints under `this.constructor.name` (`URL`, `URLSearchParams`): the
            // object's class, a subclass's too, then the text; past the depth limit the name and
            // the struct's `cut` (`URL {}`; a subclass `U [URL] {}`, by the base's
            // `Symbol.toStringTag`), or, when that is empty, `[Object]`.
            let text = self.field_place(&res, rty, 0);
            let cut = self.field_place(&res, rty, 1);
            let cut_name = match &base {
                Some(base) => format!("{name} [{base}]"),
                None => name.clone(),
            };
            let cut_text = |lw: &mut Self| {
                let n = lw.str_len(Operand::Copy(cut.clone()));
                let given =
                    lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, n, cint(0, Ty::U64)));
                let (given_bb, plain_bb, done) = (lw.new_block(), lw.new_block(), lw.new_block());
                lw.branch(given, given_bb, plain_bb);
                lw.switch_to(given_bb);
                lw.push_text(buf, &cut_name);
                let a = lw.addr(cut.clone());
                lw.push_str(buf, a);
                lw.goto(done);
                lw.switch_to(plain_bb);
                lw.push_text(buf, "[Object]");
                lw.goto(done);
                lw.switch_to(done);
            };
            self.within_depth_by(buf, depth, cut_text, None, |lw, _| {
                // The name and the text are one piece, like a custom inspect's string.
                let start = lw.builder_len(buf);
                lw.push_text(buf, &name);
                let a = lw.addr(text.clone());
                lw.push_str(buf, a);
                lw.inspect_atom(buf, start);
            });
        } else if self.is_native_inspect(rty) {
            // What Node prints for one of its own objects (`ArrayBuffer`, `URL`): the text, cut
            // past the depth limit to the struct's `cut` (`URL {}`), or, when that is empty, to
            // `[ArrayBuffer]`, as Node cuts its objects.
            let text = self.field_place(&res, rty, 0);
            let cut = self.field_place(&res, rty, 1);
            let cut_text = |lw: &mut Self| {
                let n = lw.str_len(Operand::Copy(cut.clone()));
                let given =
                    lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, n, cint(0, Ty::U64)));
                let (given_bb, named_bb, done) = (lw.new_block(), lw.new_block(), lw.new_block());
                lw.branch(given, given_bb, named_bb);
                lw.switch_to(given_bb);
                let a = lw.addr(cut.clone());
                lw.push_str(buf, a);
                lw.goto(done);
                lw.switch_to(named_bb);
                lw.push_text(buf, &format!("[{name}]"));
                lw.goto(done);
                lw.switch_to(done);
            };
            self.within_depth_by(buf, depth, cut_text, None, |lw, _| {
                lw.push_inspect_text(buf, &text);
            });
        } else if self.is_regexp_inspect(rty) {
            // A regex: its text at any depth, as Node prints it, and at `%o`'s depth within the
            // limit its hidden `lastIndex` after it (`/a/g { [lastIndex]: 0 }`).
            let text = self.field_place(&res, rty, 0);
            let at = self.field_place(&res, rty, 1);
            let cut_text = |lw: &mut Self| lw.push_inspect_text(buf, &text);
            self.within_depth_by(buf, depth, cut_text, None, |lw, _| {
                lw.push_inspect_text(buf, &text);
                if !lw.hidden_on() {
                    return;
                }
                let hidden = lw.hidden_depth(depth);
                let (hidden_bb, done) = (lw.new_block(), lw.new_block());
                lw.branch(hidden, hidden_bb, done);
                lw.switch_to(hidden_bb);
                lw.push_text(buf, " { [lastIndex]: ");
                let f64_ = lw.cx.intern(TyKind::Float(velt_sema::hir::FloatTy::F64));
                lw.push_scalar(buf, Operand::Copy(at.clone()), f64_);
                lw.push_text(buf, " }");
                lw.goto(done);
                lw.switch_to(done);
            });
        } else if self.is_typed_inspect(rty) {
            // A typed array: its values as the array below prints them, and at `%o`'s depth its
            // hidden entries after them (`Uint8Array(1) [ 0, [BYTES_PER_ELEMENT]: 1, … ]`).
            let values = self.field_place(&res, rty, 0);
            let vty = self.cx.adt_field_tys(rty)[0];
            let TyKind::Array(e) = self.cx.kind(vty) else {
                crate::lower::ice("TypedInspect's values are not an array")
            };
            let nums: [Place; 3] =
                std::array::from_fn(|i| self.field_place(&res, rty, i as u32 + 1));
            let (tag, cut) = Self::array_tag(&name, base.as_deref());
            let cut = |lw: &mut Self| {
                let arr = lw.content(&values, vty);
                lw.push_cut_array(buf, &arr, (&name, &tag, &cut), depth);
            };
            self.within_depth_by(buf, depth, cut, None, |lw, child| {
                let arr = lw.content(&values, vty);
                lw.push_array_name(buf, &arr, &name, &tag);
                if !lw.hidden_on() {
                    return lw.format_nested(buf, &values, vty, depth);
                }
                let (plain_bb, hidden_bb, done) = (lw.new_block(), lw.new_block(), lw.new_block());
                let hidden = lw.hidden_depth(depth);
                lw.branch(hidden, hidden_bb, plain_bb);
                lw.switch_to(plain_bb);
                lw.format_nested(buf, &values, vty, depth);
                lw.goto(done);
                lw.switch_to(hidden_bb);
                lw.format_typed_hidden(buf, &arr, e, &child, nums);
                lw.goto(done);
                lw.switch_to(done);
            });
        } else if let TyKind::Array(_) = self.cx.kind(rty) {
            // An array: after the name and its length, as Node prints an array subclass or a
            // typed array (`Uint8Array(3) [ 1, 2, 3 ]`), cut to `[Uint8Array]` past the depth
            // limit. A program's subclass of a std class also shows the std class, as Node tags
            // a typed array's subclass (`V(2) [Int16Array] [ 0, 5 ]`, `[V [Int16Array]]`).
            let (tag, cut) = Self::array_tag(&name, base.as_deref());
            let cut = |lw: &mut Self| {
                let arr = lw.content(&res, rty);
                lw.push_cut_array(buf, &arr, (&name, &tag, &cut), depth);
            };
            self.within_depth_by(buf, depth, cut, None, |lw, _| {
                let arr = lw.content(&res, rty);
                lw.push_array_name(buf, &arr, &name, &tag);
                lw.format_nested(buf, &res, rty, depth);
            });
        } else {
            // The string, or the name before the value, is kept as one piece when the value is
            // broken across lines: node inserts a custom inspect's text as it is.
            let start = self.builder_len(buf);
            self.push_text(buf, &format!("{name} "));
            self.inspect_atom(buf, start);
            self.format_nested(buf, &res, rty, depth);
        }
        self.drop_glue(res, rty);
    }

    /// `call`, which runs code of the program during a print: a custom inspect, an error's getter.
    pub(super) fn inspect_user_code<R>(&mut self, call: impl FnOnce(&mut Self) -> R) -> R {
        // What it prints is numbered on its own (std's `inspectSave`),
        // with custom inspect pieces of its own (`inspectAtomsSave`).
        let saved = hooks::inspect_save(self).map(|save| save.emit(self).op());
        let atoms = hooks::inspect_atoms_save(self).map(|save| save.emit(self).op());
        // A panic of the code that the program catches restores both on its way out (#3558):
        // the floor of the pieces' stack would stay raised, and the stack's block never go.
        let key = self.temp(Ty::Bool);
        let (s, a) = (saved.clone(), atoms.clone());
        let restore: crate::lower::cleanup::Awaited = std::rc::Rc::new(move |lw| {
            if let Some(r) = a
                .clone()
                .and_then(|s| hooks::inspect_atoms_restore(lw, ty::U64::arg(s)))
            {
                _ = r.emit(lw);
            }
            if let Some(r) = s
                .clone()
                .and_then(|s| hooks::inspect_restore(lw, ty::U64::arg(s)))
            {
                _ = r.emit(lw);
            }
        });
        self.push_scope(crate::lower::ScopeKind::Temps);
        self.own_run(key, restore.clone(), restore);
        let res = call(self);
        self.take_run(key);
        self.pop_scope();
        if let Some(restore) =
            atoms.and_then(|s| hooks::inspect_atoms_restore(self, ty::U64::arg(s)))
        {
            _ = restore.emit(self);
        }
        if let Some(restore) = saved.and_then(|s| hooks::inspect_restore(self, ty::U64::arg(s))) {
            _ = restore.emit(self);
        }
        res
    }

    /// The tag after an array-like custom inspect's name and length, and its text past the depth
    /// limit: a program's subclass of a std class also shows the std class, as Node tags a typed
    /// array's subclass (`V(2) [Int16Array] [ 0, 5 ]`, `[V [Int16Array]]`).
    fn array_tag(name: &str, base: Option<&str>) -> (String, String) {
        match base {
            Some(base) => (format!("[{base}] "), format!("[{name} [{base}]]")),
            None => (String::new(), format!("[{name}]")),
        }
    }

    /// The array whose content is at `arr` past the depth limit: `cut` (`[Uint8Array]`), but an
    /// empty one is shown (`Uint8Array(0) []`), as Node looks at its entries first. At `%o`'s
    /// depth its hidden entries count, so it is cut.
    fn push_cut_array(
        &mut self,
        buf: &Operand,
        arr: &Place,
        (name, tag, cut): (&str, &str, &str),
        depth: &Operand,
    ) {
        let (full_bb, empty_bb, done) = (self.new_block(), self.new_block(), self.new_block());
        if self.hidden_on() {
            let plain_bb = self.new_block();
            let hidden = self.hidden_depth(depth);
            self.branch(hidden, full_bb, plain_bb);
            self.switch_to(plain_bb);
        }
        let len = Operand::Copy(proj(arr, Proj::Field(1)));
        let some = Rvalue::Binary(BinOp::Ne, len, cint(0, Ty::U64));
        let some = self.rvalue_temp(Ty::Bool, some);
        self.branch(some, full_bb, empty_bb);
        self.switch_to(empty_bb);
        self.push_array_name(buf, arr, name, tag);
        self.push_text(buf, "[]");
        self.goto(done);
        self.switch_to(full_bb);
        self.push_text(buf, cut);
        self.goto(done);
        self.switch_to(done);
    }

    /// `name(n) tag` for the array whose content is at `arr`, kept as one piece when the value is
    /// broken across lines (`Uint8Array(3) `).
    fn push_array_name(&mut self, buf: &Operand, arr: &Place, name: &str, tag: &str) {
        let start = self.builder_len(buf);
        let len = Operand::Copy(proj(arr, Proj::Field(1)));
        self.push_text(buf, &format!("{name}("));
        let u64_ = self.cx.intern(TyKind::Int(velt_sema::hir::IntTy::U64));
        self.push_scalar(buf, len, u64_);
        self.push_text(buf, &format!(") {tag}"));
        self.inspect_atom(buf, start);
    }

    /// The name a `ty` object whose `[INSPECT]()` is `m` is printed under, and the std class it
    /// shows beside it, one decision per class: a class of [`FIXED_NAMES`] prints std's class
    /// alone (`Headers { … }` for a `class H extends Headers`); any other prints its own class,
    /// with the std class that declares `m` when that is another class (a program's
    /// `class V extends Int16Array` prints `V(2) [Int16Array] [ … ]`, a `class U extends URL`
    /// cuts to `U [URL] {}`).
    fn inspect_name(&mut self, ty: TyId, m: DefId) -> (String, Option<String>) {
        if let Some(fixed) = self.fixed_inspect_name(ty, m) {
            return (fixed, None);
        }
        (self.cx.type_name(ty), self.std_inspect_owner(ty, m))
    }

    /// The name of the std class that declares `[INSPECT]()` method `m`, when it is not `ty`'s own
    /// class; `None` for a program's method or `ty`'s class's own.
    fn std_inspect_owner(&self, ty: TyId, m: DefId) -> Option<String> {
        let owner = self.cx.fn_def(m).self_ty?;
        let od = self.class_def(owner)?;
        let std = velt_common::std_modules::is_std(&self.cx.adt_def(od).name);
        (std && Some(od) != self.class_def(ty)).then(|| self.cx.type_name(owner))
    }

    /// The name a `ty` object is printed under when its `[INSPECT]()` `m` is one of
    /// [`FIXED_NAMES`]' classes': std's class the object is or extends, not a program's subclass
    /// (`Headers { … }` for a `class H extends Headers`, `File { … }` for a `File`, which has
    /// `Blob`'s). `None` for every other class, which prints under its own name, as Node writes
    /// `this.constructor.name` for an `EventTarget`, an `Event` or an `AbortController`.
    fn fixed_inspect_name(&mut self, ty: TyId, m: DefId) -> Option<String> {
        let owner = self.class_def(self.cx.fn_def(m).self_ty?)?;
        if !FIXED_NAMES.contains(&self.cx.adt_def(owner).name.as_str()) {
            return None;
        }
        let mut class = ty;
        for _ in 0..16 {
            let TyKind::Adt(d, args) = self.cx.kind(class) else {
                return None;
            };
            let def = self.cx.adt_def(d);
            if velt_common::std_modules::is_std(&def.name) {
                return Some(self.cx.type_name(class));
            }
            class = self.cx.subst(def.base?, &args);
        }
        None
    }

    /// The definition of class type `ty`.
    fn class_def(&self, ty: TyId) -> Option<DefId> {
        match self.cx.kind(ty) {
            TyKind::Adt(d, _) => Some(d),
            _ => None,
        }
    }

    /// The string at `text` (a custom inspect's), kept as one piece when the value around it is
    /// broken across lines: node inserts a custom inspect's text as it is.
    fn push_inspect_text(&mut self, buf: &Operand, text: &Place) {
        let start = self.builder_len(buf);
        let a = self.addr(text.clone());
        self.push_str(buf, a);
        self.inspect_atom(buf, start);
    }

    /// Is `ty` std's `NativeInspect` (std/lang/typed_array/native_inspect.velt), the result of an
    /// `[INSPECT]()` that prints one of Node's own objects?
    fn is_native_inspect(&self, ty: TyId) -> bool {
        const NAME: &str = velt_common::std_item!(lang_typed_array_native_inspect, "NativeInspect");
        matches!(self.cx.kind(ty), TyKind::Adt(d, _) if self.cx.adt_def(d).name == NAME)
    }

    /// Is `ty` std's `RegExpInspect` (std/text/regex/regexp_inspect.velt), what a regex's
    /// `[INSPECT]()` returns: its text and its `lastIndex`?
    fn is_regexp_inspect(&self, ty: TyId) -> bool {
        const NAME: &str = velt_common::std_item!(text_regex_regexp_inspect, "RegExpInspect");
        matches!(self.cx.kind(ty), TyKind::Adt(d, _) if self.cx.adt_def(d).name == NAME)
    }

    /// Is `ty` std's `TypedInspect` (std/lang/typed_array/typed_inspect.velt), what a typed
    /// array's `[INSPECT]()` returns: its values and the numbers of `%o`'s hidden entries?
    fn is_typed_inspect(&self, ty: TyId) -> bool {
        const NAME: &str = velt_common::std_item!(lang_typed_array_typed_inspect, "TypedInspect");
        matches!(self.cx.kind(ty), TyKind::Adt(d, _) if self.cx.adt_def(d).name == NAME)
    }

    /// Is `ty` std's `NamedInspect` (std/lang/typed_array/named_inspect.velt), the result of an
    /// `[INSPECT]()` whose text follows the name of the object's class?
    fn is_named_inspect(&self, ty: TyId) -> bool {
        const NAME: &str = velt_common::std_item!(lang_typed_array_named_inspect, "NamedInspect");
        matches!(self.cx.kind(ty), TyKind::Adt(d, _) if self.cx.adt_def(d).name == NAME)
    }
}
