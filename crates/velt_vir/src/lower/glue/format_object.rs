//! Objects as `console.log` prints them, like Node: `Name { a: 1, b: 'x' }` (`{ … }` for an
//! anonymous object type), `Name {}` without shown fields, `[Name]` (`[Object]`) past the depth
//! limit. Private zero-sized fields are hidden, and so is an absent optional field (`a?: T`) of an
//! object type, as Node leaves out a missing key.

use velt_sema::hir::{AdtKind, TyId, TyKind};

use crate::lower::glue::format::DEPTH;
use crate::lower::glue::literals::inspect_key;
use crate::lower::hook_calls::{self as hooks, ty, HookTy};
use crate::lower::{cint, FnLower};
use crate::vir::{self, BinOp, BlockId, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

impl FnLower<'_, '_> {
    /// An object `Name { a: 1, b: 'x' }` (`{ … }` without a name), `Name {}` when it shows no
    /// fields, else `[Name]` (`[Object]`) past node's depth limit; `place` holds the struct
    /// value or, for classes, the object pointer. `obj`: the object's address when it may be
    /// part of a cycle.
    pub(super) fn format_object(
        &mut self,
        buf: &Operand,
        name: Option<String>,
        place: &Place,
        ty: TyId,
        obj: Option<Operand>,
        depth: &Operand,
    ) {
        let shown = self.shown_fields(ty);
        for (_, n, t) in &shown {
            self.check_void_field(n, *t);
        }
        if !shown.is_empty() {
            return self.format_shown(buf, name, (place, ty), shown, obj, depth);
        }
        let text = no_fields_text(&name);
        // One with keys its type lacks shows them, and is cut at the depth limit.
        let Some(has) = self.has_extras(place, ty) else {
            return self.format_no_fields(buf, &name, ty, &text, depth);
        };
        let (keys, none, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(has, keys, none);
        self.switch_to(none);
        self.format_no_fields(buf, &name, ty, &text, depth);
        self.goto(done);
        self.switch_to(keys);
        self.format_shown(buf, name, (place, ty), shown, obj, depth);
        self.goto(done);
        self.switch_to(done);
    }

    /// [`Self::format_object`] of an object that has a key to show.
    fn format_shown(
        &mut self,
        buf: &Operand,
        name: Option<String>,
        (place, ty): (&Place, TyId),
        shown: Vec<(u32, String, TyId)>,
        obj: Option<Operand>,
        depth: &Operand,
    ) {
        let optional = self.optional_fields(ty, &shown);
        let empty = optional.iter().all(|o| *o).then(|| self.new_block());
        if let Some(done) = empty {
            self.format_empty_past_depth(buf, &name, place, ty, (&shown, depth), done);
        }
        self.format_filled(buf, name, place, ty, (&shown, &optional), obj, depth);
        if let Some(done) = empty {
            self.goto(done);
            self.switch_to(done);
        }
    }

    /// Past the depth limit, an object of a type whose fields are all optional prints as one
    /// without fields (`{}`), and not cut, when it has none: Node looks at an object's keys
    /// before it checks the depth. Goes on to `done` then, and in the current block otherwise.
    fn format_empty_past_depth(
        &mut self,
        buf: &Operand,
        name: &Option<String>,
        place: &Place,
        ty: TyId,
        (shown, depth): (&[(u32, String, TyId)], &Operand),
        done: BlockId,
    ) {
        let past = Rvalue::Binary(BinOp::Gt, depth.clone(), cint(DEPTH, Ty::U32));
        let past = self.rvalue_temp(Ty::Bool, past);
        let (look, filled) = (self.new_block(), self.new_block());
        self.branch(past, look, filled);
        self.switch_to(look);
        // Keys its type lacks count too (extra_lists.rs).
        if let Some(extras) = self.has_extras(place, ty) {
            let next = self.new_block();
            self.branch(extras, filled, next);
            self.switch_to(next);
        }
        for (index, _, t) in shown {
            let fp = self.field_place(place, ty, *index);
            let present = self.field_present(&fp, ty, *index, *t);
            let next = self.new_block();
            self.branch(present, filled, next);
            self.switch_to(next);
        }
        let text = no_fields_text(name);
        self.format_no_fields(buf, name, ty, &text, depth);
        self.goto(done);
        self.switch_to(filled);
    }

    /// [`Self::format_object`] for an object with (possibly absent) `shown` fields.
    #[allow(clippy::too_many_arguments)] // the arguments of `format_object`, plus the fields
    fn format_filled(
        &mut self,
        buf: &Operand,
        name: Option<String>,
        place: &Place,
        ty: TyId,
        (shown, optional): (&[(u32, String, TyId)], &[bool]),
        obj: Option<Operand>,
        depth: &Operand,
    ) {
        let cut = format!("[{}]", name.as_deref().unwrap_or("Object"));
        // An object with its own key order places its separators at run time too.
        let own = self.cx.order_slot(ty).is_some();
        let fields = |lw: &mut Self, name: Option<String>, child: &Operand| {
            let open = name.as_ref().map(|n| format!("{n} ")).unwrap_or_default();
            // One with keys its type lacks shows them all (extra_lists.rs).
            lw.format_extras(buf, &open, (place, ty), child, |lw| {
                match own || optional.iter().any(|o| *o) {
                    true => lw.format_fields_optional(buf, name, place, ty, shown, optional, child),
                    false => lw.format_fields(buf, name, place, ty, shown, child),
                }
            });
        };
        self.format_opened(buf, &cut, obj, depth, |lw, child| fields(lw, name, &child));
    }

    /// What an object with something to show prints, at depth `depth`: `body`, given its entries'
    /// depth, within the depth limit, else `cut` (`[Name]`). `obj`: its address when it may be
    /// part of a cycle, which is then tracked.
    pub(super) fn format_opened(
        &mut self,
        buf: &Operand,
        cut: &str,
        obj: Option<Operand>,
        depth: &Operand,
        body: impl FnOnce(&mut Self, Operand),
    ) {
        // The depth limit and the cycle check, in std where the program has them checked: the
        // cycle check only where a live type can hold itself (velt_sema `live_constructs.rs`).
        let cut_text = self.str_lit(cut);
        let cut_text = self.operand_addr(cut_text, Ty::Agg(STR_AGG));
        let tracked = match &obj {
            Some(p) => {
                let id = self.rvalue_temp(Ty::U64, Rvalue::Cast(p.clone(), Ty::U64));
                let (b, c) = (ty::Str::arg(buf.clone()), ty::Str::arg(cut_text.clone()));
                hooks::open_object(self, b, c, ty::U64::arg(id), ty::U32::arg(depth.clone()))
            }
            None => None,
        };
        let open = match tracked {
            Some(open) => Some((open.emit(self).op(), true)),
            None => {
                let (b, c) = (ty::Str::arg(buf.clone()), ty::Str::arg(cut_text));
                let plain = hooks::open_plain(self, b, c, ty::U32::arg(depth.clone()));
                plain.map(|open| (open.emit(self).op(), false))
            }
        };
        let Some((open, tracked)) = open else {
            return self.within_depth(buf, depth, cut, obj.clone(), |lw, child| match obj {
                Some(p) => lw.format_once(buf, p, |lw| body(lw, child)),
                None => body(lw, child),
            });
        };
        let (open_bb, done) = (self.new_block(), self.new_block());
        self.branch(open, open_bb, done);
        self.switch_to(open_bb);
        let child = self.rvalue_temp(
            Ty::U32,
            Rvalue::Binary(BinOp::Add, depth.clone(), cint(1, Ty::U32)),
        );
        body(self, child);
        if tracked {
            self.inspect_leave(buf);
        }
        self.goto(done);
        self.switch_to(done);
    }

    /// For each of the `shown` fields: is it optional (`a?: T`), so that it shows only while
    /// present? Not in a class: Node shows a class's optional field, an own key from the start.
    pub(super) fn optional_fields(&mut self, ty: TyId, shown: &[(u32, String, TyId)]) -> Vec<bool> {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return vec![false; shown.len()];
        };
        let def = self.cx.adt_def(d);
        let class = def.kind == AdtKind::Class;
        // A field held out of line (`FieldDef::cell`) shows while its cell is there; a class's
        // optional field always shows, unless the class only declares it
        // (`FieldDef::declared_only`).
        let flags: Vec<bool> = shown
            .iter()
            .map(|(i, _, _)| {
                let f = &def.fields[*i as usize];
                ((f.optional || f.cell) && !class) || f.declared_only
            })
            .collect();
        shown
            .iter()
            .zip(flags)
            .map(|((_, _, t), opt)| {
                opt && (matches!(self.cx.kind(*t), TyKind::Option(..)) || self.cx.is_dynamic(*t))
            })
            .collect()
    }

    /// The fields an object prints: (index, name, type). ES private fields (`#x`) are hidden, as
    /// Node hides them, and so are private zero-sized fields (a marker such as std's
    /// `runtime: RuntimeHandle`); other private fields show, as Node shows a TypeScript
    /// `private` field. A hidden field (`FieldDef::hidden`, a non-enumerable property) is hidden.
    pub(super) fn shown_fields(&mut self, ty: TyId) -> Vec<(u32, String, TyId)> {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            crate::lower::ice("field format of a non-struct type")
        };
        let all: Vec<(u32, String, TyId, bool)> = self
            .cx
            .adt_def(d)
            .fields
            .iter()
            .map(|f| (f.name.clone(), f.private, f.hidden))
            .zip(self.cx.adt_field_tys(ty))
            .enumerate()
            .filter(|(_, ((_, _, hidden), _))| !hidden)
            .map(|(i, ((n, private, _), t))| (i as u32, n, t, private))
            .collect();
        // In the order the program's literals add the keys in (key_order.rs).
        let mut all = all;
        if let Some(order) = self.cx.key_order(d) {
            let at: Vec<usize> = order.iter().map(|&i| i as usize).collect();
            all.sort_by_key(|(i, ..)| at.iter().position(|&k| k == *i as usize));
        }
        // An object literal's accessor fields show as the property each stands for.
        let shown: Vec<(u32, String, TyId)> = all
            .into_iter()
            .filter(|(_, n, t, private)| {
                !n.starts_with('#') && !(*private && self.is_empty_struct(*t))
                // A `never` member of an object converted from `any` holds no value (#3121):
                // it shows as a member the object lacks.
                && !self.cx.is_never(*t)
            })
            .filter_map(|(i, n, t, _)| self.field_prop(d, &n).map(|p| (i, p, t)))
            .collect();
        // JavaScript's order: array-index names (`'404'`) first, ascending (#756).
        let names: Vec<&str> = shown.iter().map(|(_, n, _)| n.as_str()).collect();
        let order = velt_sema::property_order::js_key_order(&names);
        order
            .into_iter()
            .map(|i| {
                let (index, n, t) = &shown[i];
                // Node 26 writes a symbol key as `Symbol(d): v`, without brackets.
                let key = match velt_sema::property_order::symbol_key(n) {
                    Some(k) => symbol_key_text(k.trim_start_matches('[').trim_end_matches(']')),
                    None => inspect_key(n),
                };
                (*index, key, *t)
            })
            .collect()
    }

    /// `Name { a: 1, b: 'x' }` (or `{ … }` without a name) for the (non-empty) `shown` fields,
    /// each at depth `child`.
    fn format_fields(
        &mut self,
        buf: &Operand,
        name: Option<String>,
        place: &Place,
        ty: TyId,
        shown: &[(u32, String, TyId)],
        child: &Operand,
    ) {
        // The opening text and the first field's name form one static chunk.
        let mut pending = match &name {
            Some(n) => format!("{n} {{ "),
            None => "{ ".into(),
        };
        for (i, (index, n, t)) in shown.iter().enumerate() {
            let sep = if i > 0 { ", " } else { "" };
            pending.push_str(sep);
            self.push_key(buf, &pending, n);
            pending.clear();
            self.format_field(buf, (place, ty), (*index, n, *t), child);
        }
        self.push_hidden_accessors(buf, ty, child, ", ");
        self.push_text(buf, " }");
    }

    /// The value of field `index` (shown as `n`, of type `t`) of the `ty` object at `place`, one
    /// that isn't optional, at depth `child`.
    pub(super) fn format_field(
        &mut self,
        buf: &Operand,
        (place, ty): (&Place, TyId),
        (index, n, t): (u32, &str, TyId),
        child: &Operand,
    ) {
        match self.accessor_label(ty, index) {
            Some(label) => self.push_text(buf, label),
            // An error's `message` shows what a read gives (`error_message.rs`). Only a
            // class has it, and a class's fields are never optional here.
            None if n == "message" && self.error_message_hooked(ty) => {
                self.format_error_message(buf, place, child);
            }
            // A weak field shows its target, or `null` once it is gone (weak_fields.rs).
            None if self.cx.weak_field(ty, index).is_some() => {
                let fp = self.field_place(place, ty, index);
                let v = self.weak_value(fp, t);
                let vp = self.place_of(v, t);
                self.format_nested(buf, &vp, t, child);
                self.drop_glue(vp, t);
            }
            None => {
                let fp = self.field_place(place, ty, index);
                // A field a constructor let escape unset shows `undefined`, as in Node
                // (unset_reads.rs).
                let after = self.when_unset(&fp, ty, index, |lw| {
                    lw.push_text(buf, "undefined");
                });
                self.format_nested(buf, &fp, t, child);
                self.unset_join(after);
            }
        }
    }

    /// `before`, then the key `n` and its `: `. A symbol key whose description holds what line
    /// breaking reads as structure (a quote, a bracket, `, `) is kept as one piece, as a custom
    /// inspect's text is (std's `inspectAtom`).
    pub(super) fn push_key(&mut self, buf: &Operand, before: &str, n: &str) {
        let special = |c: char| " ,:<'\"`{[()]}".contains(c);
        let kept = n
            .strip_prefix("Symbol(")
            .and_then(|d| d.strip_suffix(')'))
            .is_some_and(|d| d.contains(special));
        if !kept {
            return self.push_text(buf, &format!("{before}{n}: "));
        }
        self.push_text(buf, before);
        let start = self.builder_len(buf);
        self.push_text(buf, n);
        self.inspect_atom(buf, start);
        self.push_text(buf, ": ");
    }

    /// [`format_fields`](Self::format_fields) for a type with optional fields: which fields
    /// show, and so where the separators go, is decided at run time. `written` is a Bool local,
    /// true once a field was printed; the opening text is the first field's separator.
    #[allow(clippy::too_many_arguments)] // the arguments of `format_fields`, plus the flags
    fn format_fields_optional(
        &mut self,
        buf: &Operand,
        name: Option<String>,
        place: &Place,
        ty: TyId,
        shown: &[(u32, String, TyId)],
        optional: &[bool],
        child: &Operand,
    ) {
        let open = match &name {
            Some(n) => format!("{n} {{ "),
            None => "{ ".into(),
        };
        let written = self.temp(Ty::Bool);
        let no = Operand::Const(vir::Const::Bool(false), Ty::Bool);
        self.assign(Place::local(written), Rvalue::Use(no));
        // In the object's own order when its type's is each object's own (key_order_word.rs).
        let items: Vec<_> = (shown.iter().zip(optional))
            .map(|((index, n, t), opt)| (*index, (*index, n.as_str(), *t, *opt)))
            .collect();
        self.each_key_in_order(place, ty, &items, |lw, &(index, n, t, opt)| {
            let fp = lw.field_place(place, ty, index);
            let skip = lw.new_block();
            if opt {
                let present = lw.field_present(&fp, ty, index, t);
                let print = lw.new_block();
                lw.branch(present, print, skip);
                lw.switch_to(print);
            }
            let (first, rest, join) = (lw.new_block(), lw.new_block(), lw.new_block());
            lw.branch(Operand::Copy(Place::local(written)), rest, first);
            lw.switch_to(first);
            lw.push_key(buf, &open, n);
            lw.goto(join);
            lw.switch_to(rest);
            lw.push_key(buf, ", ", n);
            lw.goto(join);
            lw.switch_to(join);
            lw.assign(Place::local(written), Rvalue::Use(FnLower::ctrue()));
            match lw.accessor_label(ty, index) {
                Some(label) => lw.push_text(buf, label),
                None => match lw.cx.cell_field(ty, index) {
                    Some((cell, value)) => {
                        let vp = lw.cell_value_place(&fp, t, cell);
                        lw.format_nested(buf, &vp, value, child);
                    }
                    None => {
                        let after = lw.when_unset(&fp, ty, index, |lw| {
                            lw.push_text(buf, "undefined");
                        });
                        lw.format_nested(buf, &fp, t, child);
                        lw.unset_join(after);
                    }
                },
            }
            lw.goto(skip);
            lw.switch_to(skip);
        });
        let (some, none, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(Operand::Copy(Place::local(written)), some, none);
        self.switch_to(some);
        self.push_hidden_accessors(buf, ty, child, ", ");
        self.push_text(buf, " }");
        self.goto(done);
        self.switch_to(none);
        self.push_text(buf, &no_fields_text(&name));
        self.goto(done);
        self.switch_to(done);
    }

    /// Whether optional field `index` (at `fp`, of type `t`) of `ty` is present: its presence
    /// flag for `a?: T | null` (a present `null` shows), else whether it is not `null` (`undefined`
    /// for an `a?: any`).
    pub(in crate::lower) fn field_present(
        &mut self,
        fp: &Place,
        ty: TyId,
        index: u32,
        t: TyId,
    ) -> Operand {
        // A class's declared field: by its rank in the object's word (class_order.rs).
        if let Some(p) = self.class_present(fp, ty, index) {
            return p;
        }
        match self.cx.presence_slot(ty, index) {
            Some(slot) => {
                let mut f = fp.clone();
                if let Some(Proj::Field(x)) = f.proj.last_mut() {
                    *x = slot;
                }
                Operand::Copy(f)
            }
            // `a?: any`: present unless it holds `undefined`.
            None if self.cx.is_dynamic(t) => self.any_defined(fp),
            None => self.option_is_some(fp, t),
        }
    }

    /// A `WeakMap` or a `WeakSet` (`kind`): `WeakMap { <items unknown> }`, as Node, which can't
    /// list what one holds; a subclass's own fields follow (`C [WeakMap] { <items unknown>,
    /// a: 1 }`).
    pub(super) fn format_weak(
        &mut self,
        buf: &Operand,
        place: &Place,
        ty: TyId,
        kind: &str,
        depth: &Operand,
    ) {
        let mut name = self.cx.type_name(ty);
        if name != kind {
            name = format!("{name} [{kind}]");
        }
        let shown = self.shown_fields(ty);
        self.within_depth(buf, depth, &format!("[{name}]"), None, |lw, child| {
            lw.push_text(buf, &format!("{name} {{ <items unknown>"));
            for (index, n, t) in &shown {
                lw.push_key(buf, ", ", n);
                let fp = lw.field_place(place, ty, *index);
                lw.format_nested(buf, &fp, *t, &child);
            }
            lw.push_text(buf, " }");
        });
    }

    /// An object that shows no fields: `text` (`Name {}`), or at `%o`'s depth within the limit,
    /// when its class has accessors (`AdtDef::accessors`), `Name { [f]: [Getter] }`. Past the
    /// limit it stays `text`: Node lists a prototype's accessors only within it, and prints an
    /// object without own keys before it checks the depth.
    fn format_no_fields(
        &mut self,
        buf: &Operand,
        name: &Option<String>,
        ty: TyId,
        text: &str,
        depth: &Operand,
    ) {
        if !self.hidden_on() {
            return self.push_text(buf, text);
        }
        let accessors = self.hidden_accessors(ty);
        if accessors.is_empty() {
            return self.push_text(buf, text);
        }
        let open = name.as_ref().map(|n| format!("{n} ")).unwrap_or_default();
        let full = format!("{open}{{ {accessors} }}");
        let hidden = self.hidden_depth(depth);
        let (hidden_bb, plain_bb, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(hidden, hidden_bb, plain_bb);
        self.switch_to(plain_bb);
        self.push_text(buf, text);
        self.goto(done);
        self.switch_to(hidden_bb);
        let cut = |lw: &mut Self| lw.push_text(buf, text);
        self.within_depth_by(buf, depth, cut, None, |lw, _| lw.push_text(buf, &full));
        self.goto(done);
        self.switch_to(done);
    }

    /// The accessors `%o` lists for a class instance (`AdtDef::accessors`) as Node's
    /// `showHidden` writes them after its fields, `[f]: [Getter/Setter], [g]: [Getter]`; empty
    /// when it has none.
    pub(super) fn hidden_accessors(&self, ty: TyId) -> String {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return String::new();
        };
        let one = |a: &velt_sema::hir::AccessorDef| {
            let kind = match (a.get, a.set) {
                (true, true) => "Getter/Setter",
                (true, false) => "Getter",
                _ => "Setter",
            };
            format!("[{}]: [{kind}]", inspect_key(&a.name))
        };
        let accessors = &self.cx.adt_def(d).accessors;
        accessors.iter().map(one).collect::<Vec<_>>().join(", ")
    }

    /// After an object's fields, at `%o`'s depth (`child`, its fields'), `sep` and the accessors
    /// of its class ([`Self::hidden_accessors`]); nothing for a type without accessors.
    pub(super) fn push_hidden_accessors(
        &mut self,
        buf: &Operand,
        ty: TyId,
        child: &Operand,
        sep: &str,
    ) {
        if !self.hidden_on() {
            return;
        }
        let accessors = self.hidden_accessors(ty);
        if accessors.is_empty() {
            return;
        }
        let hidden = self.hidden_depth(child);
        let (hidden_bb, done) = (self.new_block(), self.new_block());
        self.branch(hidden, hidden_bb, done);
        self.switch_to(hidden_bb);
        self.push_text(buf, &format!("{sep}{accessors}"));
        self.goto(done);
        self.switch_to(done);
    }

    /// A struct without fields (zero-sized).
    fn is_empty_struct(&self, t: TyId) -> bool {
        matches!(self.cx.kind(t), TyKind::Adt(d, _)
            if matches!(self.cx.hir.def(d), velt_sema::hir::Def::Adt(a)
                if a.kind == AdtKind::Struct && a.fields.is_empty()))
    }
}

/// An object without fields: `Name {}`, or `{}` without a name.
fn no_fields_text(name: &Option<String>) -> String {
    match name {
        Some(n) => format!("{n} {{}}"),
        None => "{}".into(),
    }
}

/// A symbol key's `Symbol(d)` as Node writes it: with the escapes of its string keys
/// (`strEscapeSequencesReplacer`: control characters, `'`, `\`, U+007F to U+009F), unquoted.
fn symbol_key_text(k: &str) -> String {
    let mut out = String::with_capacity(k.len());
    for c in k.chars() {
        match c {
            '\u{8}' => out.push_str(r"\b"),
            '\t' => out.push_str(r"\t"),
            '\n' => out.push_str(r"\n"),
            '\u{c}' => out.push_str(r"\f"),
            '\r' => out.push_str(r"\r"),
            '\'' => out.push_str(r"\'"),
            '\\' => out.push_str(r"\\"),
            '\0'..='\u{1f}' | '\u{7f}'..='\u{9f}' => {
                out.push_str(&format!(r"\x{:02X}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}
