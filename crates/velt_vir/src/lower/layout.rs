//! Aggregate layouts. Fields keep declaration order at their natural alignment (offset rounded up
//! to the field's alignment, size rounded up to the aggregate's alignment, minimum size 1).
//!
//! - A struct declared `@align(n)` has alignment `n` where that is more than its own, and its
//!   size is a multiple of it (`Cx::align_of`; docs/internals/design/package-machine-code.md §5).
//!   Every home of a value keeps it (the list: that note's §5 "As built in step 6"): heap blocks
//!   with the layout's alignment, counted boxes and generator objects with a header or lead in
//!   front, std's task blocks and module blocks rounded up, std slots copied through an
//!   8-aligned view (slot.rs), and stack slots (Cranelift, whose slots are aligned to at most 16
//!   bytes, rounds the address of one aligned above that up within a larger slot:
//!   velt_codegen_cl `Storage::Slot`).
//!
//! - `void` fields (`IoResult<void>`) are zero-sized: they have no VIR field, so HIR field `i`
//!   is VIR field [`vir_field`](Cx::vir_field)`(t, i)` (the non-`void` fields before it).
//! - Tagged enums: a base aggregate `{ tag: u32 }` sized for the largest variant, plus one "view"
//!   aggregate per variant `{ tag: u32, payload... }` reached with `Proj::Cast`. The tag is the
//!   variant index. `Result<T, E>` works the same with a `u8` tag (views: Ok, Err; a `void`
//!   payload has no field).
//! - `T | null` without a niche: `{ some: bool, value: T }` (with one, a class, `shared<T>`,
//!   `symbol` or a C pointer `Ptr<T>`, it is the word itself, 0 for none: type_kinds.rs).
//! - Class objects: `[vtable: ptr]` + all fields (base-class fields first, so a subclass object
//!   starts with its base's layout and upcasts are free). The vtable pointer exists when the
//!   class hierarchy has more than one class or any virtual slot; it points to a dispatcher
//!   function (see glue/vtable.rs).
//! - Shared boxes: `{ count: u64, value: T }`; closure environments: `{ drop: ptr, clone: ptr,
//!   transfer: ptr, captures... }` (borrowed captures are pointers; closure.rs).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{self, AdtKind, DefId, PassMode, TyId, TyKind};

use super::types::UNION_VIEW_VARIANT;
use super::{ice, Cx};
use crate::lower::record::Overview;
use crate::mangle::short_spelling;
use crate::vir::{AggId, AggLayout, Ty};

#[derive(Default)]
pub(super) struct Layouts {
    /// The aggregates of the words a C struct crosses in (c_struct_call.rs), by their types.
    pub(super) c_words: FxHashMap<Vec<Ty>, AggId>,
    /// The twins of C structs holding a word on wasm32, in C's layout (c_struct_wasm.rs).
    pub(super) c_twins: FxHashMap<TyId, AggId>,
    value: FxHashMap<TyId, AggId>,
    views: FxHashMap<TyId, Vec<AggId>>,
    objs: FxHashMap<TyId, AggId>,
    /// Roots of the class hierarchies whose objects start with a vtable pointer (built once).
    headers: Option<FxHashSet<DefId>>,
    /// The classes whose objects carry their own key order, each with the most rank slots a
    /// class of its hierarchy needs (class_order.rs, built once).
    pub(super) ordered: Option<FxHashMap<DefId, usize>>,
    /// The classes some class of the program extends, each with every class that extends it,
    /// directly or not (`Cx::has_subclasses`, `Cx::subclasses`).
    extended: Option<FxHashMap<DefId, Vec<DefId>>>,
    /// The definitions whose types never end, which nothing uses (`Cx::table_types`).
    pub(super) endless: Option<FxHashSet<DefId>>,
    /// The classes some subclass of which declares a `toString()`, and a `valueOf()` (hooks.rs,
    /// built once).
    pub(super) text_bases: Option<(FxHashSet<DefId>, FxHashSet<DefId>)>,
    /// The `valueOf()` each class declares (hooks.rs, built once).
    pub(super) value_of_fns: Option<FxHashMap<DefId, DefId>>,
    /// Class ids and depths for `instanceof` (class_ids.rs, built once).
    pub(super) class_ids: Option<FxHashMap<DefId, super::class_ids::ClassKey>>,
    /// Each class's display (class_ids.rs), made with its first table.
    pub(super) class_displays: FxHashMap<DefId, crate::vir::StaticId>,
    /// The constant texts of the classes (class_ids/texts.rs, built once), and the displays of other
    /// types that have texts, by their constructor's name.
    pub(super) class_texts: Option<super::class_ids::texts::ClassTexts>,
    pub(super) kind_displays: FxHashMap<&'static str, crate::vir::StaticId>,
    /// The display of tables of other types (class_ids.rs).
    pub(super) empty_display: Option<crate::vir::StaticId>,
    /// Whether the program has interface adapters (adapters.rs, found once).
    pub(super) adapters: Option<bool>,
    /// The layout every function wrapper's environment starts with (closure/fn_wrappers.rs).
    pub(super) fn_wrapper_env: Option<AggId>,
    /// The layout of a hidden wrapper's environment (closure/fn_wrappers.rs).
    pub(super) fn_hidden_wrapper_env: Option<AggId>,
    boxes: FxHashMap<TyId, AggId>,
    pub(super) envs: FxHashMap<(DefId, Vec<TyId>), AggId>,
    in_progress: FxHashSet<TyId>,
    /// The types being laid out, innermost last (too_large.rs names the last one).
    pub(super) laying: Vec<TyId>,
    /// Whether an aggregate's layout leaves bytes out, and its scalars (zero.rs).
    pub(super) untold: FxHashMap<AggId, bool>,
    /// Per object type, each field's presence flag ([`Cx::presence_slot`]).
    pub(super) presence: FxHashMap<TyId, std::rc::Rc<[Option<u32>]>>,
    pub(super) scalars: FxHashMap<AggId, u32>,
    array: Option<AggId>,
    text: Option<AggId>,
    closure: Option<AggId>,
    dyn_value: Option<AggId>,
    /// A poll's `cx`, its two words (async_fn/all.rs `child_cx`).
    poll_cx: Option<AggId>,
    /// The 8-aligned view of each aggregate aligned beyond 8 that sits in a std slot
    /// (slot.rs `raw_view`).
    pub(super) raw_views: FxHashMap<AggId, AggId>,
    /// Tables of generator instances (async_fn/gen_object.rs).
    pub(super) gen_tables: FxHashMap<(DefId, Vec<TyId>), crate::vir::StaticId>,
    /// State of the `Promise.all` wrapper future (async_fn/tasks.rs).
    pub(super) all_wrap: Option<AggId>,
    /// State of the settling `Promise.all` wrapper per child result type (all_settle.rs).
    pub(super) settle_wraps: FxHashMap<TyId, AggId>,
    /// State of the wrapper boxing a kept `Promise.race` per result slot type (kept.rs).
    pub(super) race_boxes: FxHashMap<TyId, AggId>,
    /// State of the wrapper widening a promise, per target promise type (async_fn/widen.rs).
    pub(super) widen_boxes: FxHashMap<TyId, AggId>,
    /// States of the wrappers adopting async externs' foreign results (async_fn/foreign_promise.rs).
    pub(super) adopt_boxes: FxHashMap<TyId, AggId>,
    /// Failure context of JSON decoders (json/).
    /// Promise-value wrappers of throwing async functions: layout and inner-state field.
    pub(super) value_wraps: FxHashMap<(DefId, Vec<TyId>), (AggId, u32)>,
    /// Vtable statics (glue/vtable.rs).
    pub(super) vtables: FxHashMap<super::VtableKey, crate::vir::StaticId>,
    /// The `any` tables code has only compared an address with (`Cx::table_mark`): empty statics,
    /// which become the tables where a value of the type is held as `any` after all.
    pub(super) marks: FxHashMap<TyId, crate::vir::StaticId>,
    /// The classes code of this pass allocates an object of, with their bases; the definitions of
    /// those shared code allocates, at whatever type arguments; and the classes of the program whose
    /// `any` table was asked for while none was allocated (`Cx::note_made`).
    pub(super) made: FxHashSet<TyId>,
    pub(super) made_defs: FxHashSet<DefId>,
    pub(super) unmade_held: FxHashSet<TyId>,
    /// Instantiation tables of generic interface methods, per (impl, concrete type, slot), and
    /// the type argument lists of each slot (glue/generic_slots.rs).
    pub(super) slot_tables: FxHashMap<(u32, TyId, u32), crate::vir::StaticId>,
    pub(super) generic_slots: FxHashMap<super::glue::SlotKey, super::glue::GenericSlot>,
    pub(super) drop_memo: FxHashMap<TyId, bool>,
    /// `Cx::fields_of` per type.
    pub(super) fields_of: FxHashMap<TyId, std::rc::Rc<[TyId]>>,
    /// `Cx::tracked` per type.
    pub(super) tracked_memo: FxHashMap<TyId, bool>,
    /// Memoized `collected` answers, by hierarchy (boxing/cycles.rs).
    pub(super) collected: FxHashMap<DefId, bool>,
    /// Foreign (runtime-facing) layouts of types containing boxed values (foreign.rs).
    pub(super) foreign: FxHashMap<TyId, Ty>,
}

impl Cx<'_> {
    pub(super) fn size_align(&self, t: Ty) -> (u32, u32) {
        match t {
            Ty::Agg(a) => {
                let l = &self.aggs[a.0 as usize];
                (l.size, l.align)
            }
            Ty::Unit => (0, 1),
            s => match (s.scalar_size(), s.scalar_align()) {
                (Some(n), Some(a)) => (n, a),
                _ => ice("scalar size"),
            },
        }
    }

    /// Lay out `tys` in order at natural alignment.
    pub(super) fn new_agg(&mut self, name: String, tys: &[Ty]) -> AggId {
        let mut off = 0u64;
        let mut align = 1u32;
        let mut fields = vec![];
        for &t in tys {
            if t == Ty::Unit {
                ice(format_args!("zero-sized field in aggregate {name}"));
            }
            let (s, a) = self.size_align(t);
            off = off.next_multiple_of(u64::from(a));
            fields.push((t, off));
            off += u64::from(s);
            align = align.max(a);
        }
        let size = off.max(1).next_multiple_of(u64::from(align));
        let l = self.checked_layout(name, size, align, fields);
        self.push_agg(l)
    }

    /// `@align(n)`: layout `a` aligned to `n` where that is more than its own, and its size a
    /// multiple of it, so each element of an array starts on such a boundary.
    fn raise_align(&mut self, a: AggId, n: u32) {
        let l = &mut self.aggs[a.0 as usize];
        l.align = l.align.max(n);
        l.size = l.size.next_multiple_of(l.align);
    }

    /// Register a finished layout (async state structs compute their own, see async_fn/).
    pub(super) fn push_agg(&mut self, l: AggLayout) -> AggId {
        self.aggs.push(l);
        AggId(self.aggs.len() as u32 - 1)
    }

    pub(super) fn array_agg(&mut self) -> AggId {
        if let Some(a) = self.lay.array {
            return a;
        }
        let a = self.new_agg(crate::ARRAY_AGG_NAME.into(), &[Ty::Ptr, Ty::U64, Ty::U64]);
        self.lay.array = Some(a);
        a
    }

    /// The aggregate string bytes are read through (`STR_TEXT_AGG_NAME`).
    pub(super) fn text_agg(&mut self) -> AggId {
        if let Some(a) = self.lay.text {
            return a;
        }
        let a = self.new_agg(crate::STR_TEXT_AGG_NAME.into(), &[Ty::U8]);
        self.lay.text = Some(a);
        a
    }

    pub(super) fn closure_agg(&mut self) -> AggId {
        if let Some(a) = self.lay.closure {
            return a;
        }
        let a = self.new_agg("closure".into(), &[Ty::Ptr, Ty::Ptr]);
        self.lay.closure = Some(a);
        a
    }

    /// The two words of a poll's `cx` (rt_abi_async.md §1): its await word and its waker.
    pub(super) fn cx_agg(&mut self) -> AggId {
        if let Some(a) = self.lay.poll_cx {
            return a;
        }
        let a = self.new_agg("cx".into(), &[Ty::Ptr, Ty::Ptr]);
        self.lay.poll_cx = Some(a);
        a
    }

    pub(super) fn dyn_agg(&mut self) -> AggId {
        if let Some(a) = self.lay.dyn_value {
            return a;
        }
        let a = self.new_agg("dyn".into(), &[Ty::Ptr, Ty::Ptr]);
        self.lay.dyn_value = Some(a);
        a
    }

    /// Aggregate of a by-value struct/anon/tuple/option/enum/result type.
    pub(super) fn value_agg(&mut self, t: TyId) -> AggId {
        super::record::answer("layout", t, |_| self.find_value_agg(t))
    }

    fn find_value_agg(&mut self, t: TyId) -> AggId {
        if let Some(&a) = self.lay.value.get(&t) {
            return a;
        }
        if !self.lay.in_progress.insert(t) {
            ice(format_args!(
                "type `{}` contains itself without indirection",
                self.type_name(t)
            ));
        }
        self.lay.laying.push(t);
        let a = match self.kind(t) {
            TyKind::Adt(d, _) if matches!(self.hir.def(d), hir::Def::Enum(_)) => {
                self.tagged_base(t, Ty::U32)
            }
            TyKind::Result(..) => self.tagged_base(t, Ty::U8),
            TyKind::Adt(d, _) => {
                // Fields, then presence flags (`Cx::presence_slot`).
                let tys = self.part_types(t);
                let tys = self.stored_tys(tys);
                let name = self.type_name(t);
                let noted = self.too_large.len();
                let a = self.new_agg(name, &tys);
                // A C struct's layout is C's: sema refuses `@align` on one.
                if self.too_large.len() > noted {
                    // A placeholder: the program isn't built.
                } else if self.c_struct(t) {
                    self.assert_c_layout(t, a);
                } else if let Some(n) = self.align_of(d) {
                    self.raise_align(a, n);
                }
                a
            }
            TyKind::Tuple(es) => {
                let state = es
                    .last()
                    .is_some_and(|&t| *self.raw_kind(t) == TyKind::Never);
                let mut tys = self.stored_tys(es);
                // A tuple view type's word before the elements (tuple_view.rs).
                if self.tuple_view(t) {
                    tys.insert(0, Ty::Ptr);
                }
                let name = if state {
                    crate::STATE_AGG_NAME
                } else {
                    "tuple"
                };
                self.new_agg(name.into(), &tys)
            }
            TyKind::Option(e, _) => {
                let vt = self.ty(e);
                self.new_agg("option".into(), &[Ty::Bool, vt])
            }
            k => ice(format_args!("no value aggregate for {k:?}")),
        };
        self.lay.laying.pop();
        self.lay.in_progress.remove(&t);
        self.lay.value.insert(t, a);
        a
    }

    /// VIR types of the fields that occupy memory (`void` fields have none).
    fn stored_tys(&mut self, fields: Vec<TyId>) -> Vec<Ty> {
        fields
            .into_iter()
            .map(|f| self.ty(f))
            .filter(|&t| t != Ty::Unit)
            .collect()
    }

    /// VIR field index of HIR field `i` of a struct/tuple value or class object `t` (after the
    /// vtable pointer, skipping `void` fields). Meaningless for a `void` field itself.
    pub(super) fn vir_field(&mut self, t: TyId, i: u32) -> u32 {
        let (tys, base): (std::rc::Rc<[TyId]>, u32) = match *self.raw_kind(t) {
            TyKind::Tuple(ref es) => (es.as_slice().into(), self.tuple_view_base(t)),
            TyKind::Adt(d, _) if self.is_class(t) => {
                let mut base = self.obj_field_base(t);
                // Past the key order record (class_order.rs).
                if let Some(rec) = self.class_record(d).filter(|r| i as usize >= r.after) {
                    base += rec.words;
                }
                (self.fields_of(t), base)
            }
            TyKind::Adt(..) => (self.fields_of(t), 0),
            ref k => ice(format_args!("field of {k:?}")),
        };
        // Past the fields: a struct's presence flags (`Cx::part_types`, `Cx::presence_slot`),
        // stored after them in field order.
        if i as usize >= tys.len() {
            let stored = tys.iter().filter(|&&f| !self.is_unit(f)).count();
            return base + (stored + i as usize - tys.len()) as u32;
        }
        let before = tys[..i as usize]
            .iter()
            .filter(|&&f| !self.is_unit(f))
            .count();
        base + before as u32
    }

    /// Base aggregate of a tagged enum/result: `{ tag }` sized to hold every variant view.
    fn tagged_base(&mut self, t: TyId, tag: Ty) -> AggId {
        let views = self.variant_views(t, tag);
        let (mut size, mut align) = (1, 1);
        for v in &views {
            let l = &self.aggs[v.0 as usize];
            size = size.max(l.size);
            align = align.max(l.align);
        }
        self.lay.views.insert(t, views);
        let (name, _) = self.tagged_names(t);
        self.push_agg(AggLayout {
            name,
            size: size.next_multiple_of(align),
            align,
            fields: vec![(tag, 0)],
        })
    }

    /// What the layout of a tagged enum/result `t` is called, and each of its variants. A union
    /// goes by its members at `t`'s type arguments: its definition may be a generic one
    /// (`string | T` at `T = number`) or, where the program writes `string | number` anywhere, that
    /// one, and a function's fingerprint has the name in it, which must not change with what else
    /// the program holds. The members are in the order of their tags: `velt dev` keeps a value over
    /// a reload when its layout's name is the same. A long text is cut: in a syntax tree that is one
    /// union of its nodes each member spells them all.
    fn tagged_names(&mut self, t: TyId) -> (String, Vec<String>) {
        let names: Vec<String> = match self.kind(t) {
            TyKind::Adt(d, _) => (self.enum_def(d).variants.iter())
                .map(|v| v.name.clone())
                .collect(),
            _ => vec!["Ok".into(), "Err".into()],
        };
        if !self.is_union(t) {
            return (self.type_name(t), names);
        }
        let mut members = vec![];
        for (i, name) in names.into_iter().enumerate() {
            members.push(match name == UNION_VIEW_VARIANT {
                true => name,
                false => {
                    let member = self.variant_tys(t, i as u32)[0];
                    short_spelling(self.type_key(member))
                }
            });
        }
        (short_spelling(members.join(" | ")), members)
    }

    fn variant_views(&mut self, t: TyId, tag: Ty) -> Vec<AggId> {
        let (base, names) = self.tagged_names(t);
        let mut views = vec![];
        for (i, vname) in names.into_iter().enumerate() {
            let mut tys = vec![tag];
            for p in self.variant_tys(t, i as u32) {
                match self.ty(p) {
                    // `Result<void, E>`: the Ok view has no payload field.
                    Ty::Unit => {}
                    vt => tys.push(vt),
                }
            }
            views.push(self.new_agg(format!("{base}::{vname}"), &tys));
        }
        views
    }

    /// View aggregate of variant `v` of a tagged enum / result type.
    pub(super) fn view(&mut self, t: TyId, v: u32) -> AggId {
        super::record::answer("view", (t, v), |_| self.find_view(t, v))
    }

    fn find_view(&mut self, t: TyId, v: u32) -> AggId {
        self.value_agg(t);
        self.lay.views.get(&t).unwrap_or_else(|| ice("enum views"))[v as usize]
    }

    /// Heap object layout of a concrete class type.
    pub(super) fn obj_agg(&mut self, t: TyId) -> AggId {
        super::record::answer("object", t, |_| self.find_obj_agg(t))
    }

    fn find_obj_agg(&mut self, t: TyId) -> AggId {
        if let Some(&a) = self.lay.objs.get(&t) {
            return a;
        }
        let TyKind::Adt(d, _) = self.kind(t) else {
            ice("object layout of a non-class type")
        };
        if self.hir.is_head(d) {
            let class = self.type_name(t);
            ice(format_args!("class `{class}` is in the program by its name alone, and a value of it is laid out"));
        }
        let mut tys = vec![];
        if self.has_header(d) {
            tys.push(Ty::Ptr);
        }
        let mut fields = self.adt_field_tys(t);
        // The key order record, after the fields of a standard library base class
        // (class_order.rs).
        if let Some(rec) = self.class_record(d) {
            let rest = fields.split_off(rec.after.min(fields.len()));
            tys.extend(self.stored_tys(fields));
            tys.extend((0..rec.words).map(|_| Ty::U64));
            fields = rest;
        }
        // The keys the type of an object literal lacks, after them (extra_keys.rs). An object of a class may
        // be written to as one of its base, which has room for them then.
        let extras = self.extras_part(t);
        debug_assert!(
            extras.is_some() || !self.base_keeps_extras(d),
            "ICE: `{}` has no room for the keys its base class keeps",
            self.type_name(t)
        );
        fields.extend(extras);
        tys.extend(self.stored_tys(fields));
        let name = format!("{}{}", self.type_name(t), crate::OBJECT_AGG_SUFFIX);
        self.lay.laying.push(t);
        let a = self.new_agg(name, &tys);
        self.lay.laying.pop();
        self.lay.objs.insert(t, a);
        a
    }

    /// VIR field index of HIR field 0 in a class object: after the vtable pointer, when it has
    /// one.
    pub(super) fn obj_field_base(&mut self, t: TyId) -> u32 {
        match self.kind(t) {
            TyKind::Adt(d, _) => self.has_header(d) as u32,
            _ => ice("object field of a non-class type"),
        }
    }

    /// Does the class hierarchy of `d` need a vtable pointer in every object? It is decided per
    /// hierarchy, so the leaves have one too; whether a class reference may hold a subclass
    /// instance (what the transfer checks in transfer.rs ask) is
    /// [`has_subclasses`](Self::has_subclasses).
    pub(super) fn has_header(&mut self, d: DefId) -> bool {
        crate::lower::record::answer("has_header", d, |o| self.find_has_header(d, o))
    }

    fn find_has_header(&mut self, d: DefId, o: Overview<'_>) -> bool {
        let root = self.class_root(d);
        if self.lay.headers.is_none() {
            self.lay.headers = Some(self.hierarchy_headers(o));
        }
        self.lay.headers.as_ref().is_some_and(|h| h.contains(&root))
    }

    /// The roots of the class hierarchies that need a vtable pointer: one pass over all classes
    /// (scanning them per hierarchy was quadratic in the number of classes).
    fn hierarchy_headers(&self, o: Overview<'_>) -> FxHashSet<DefId> {
        let mut roots = FxHashSet::default();
        for i in 0..self.hir.all_defs(o).len() {
            let id = DefId(i as u32);
            if let hir::Def::Adt(a) = self.hir.def(id) {
                // A class whose dispose hook may keep `this` switches its object's table when it
                // does (glue/dispose_keeps.rs).
                let keeps = self.keeps_this(id);
                if a.kind == AdtKind::Class && (a.base.is_some() || !a.vtable.is_empty() || keeps) {
                    roots.insert(self.class_root(id));
                }
            }
        }
        roots
    }

    /// Does some class of the program extend class `d`? A reference of such a class type may
    /// hold an instance of any of them, so what it reaches is not in its own fields; a class
    /// nothing extends holds exactly its own. The answer is over the whole program, like
    /// [`has_header`](Self::has_header), which it implies.
    pub(super) fn has_subclasses(&mut self, d: DefId) -> bool {
        super::record::answer("has_subclasses", d, |o| self.find_has_subclasses(d, o))
    }

    fn find_has_subclasses(&mut self, d: DefId, o: Overview<'_>) -> bool {
        self.extended(o).contains_key(&d)
    }

    /// Every class of the program that extends class `d`, directly or not.
    pub(super) fn subclasses(&mut self, d: DefId) -> Vec<DefId> {
        super::record::answer("subclasses", d, |o| self.find_subclasses(d, o))
    }

    fn find_subclasses(&mut self, d: DefId, o: Overview<'_>) -> Vec<DefId> {
        self.extended(o).get(&d).cloned().unwrap_or_default()
    }

    fn extended(&mut self, o: Overview<'_>) -> &FxHashMap<DefId, Vec<DefId>> {
        if self.lay.extended.is_none() {
            self.lay.extended = Some(self.extended_classes(o));
        }
        self.lay
            .extended
            .as_ref()
            .unwrap_or_else(|| ice("extended classes not built"))
    }

    fn extended_classes(&self, o: Overview<'_>) -> FxHashMap<DefId, Vec<DefId>> {
        let mut extended: FxHashMap<DefId, Vec<DefId>> = FxHashMap::default();
        for (i, def) in self.hir.all_defs(o).iter().enumerate() {
            let hir::Def::Adt(a) = def else { continue };
            let mut base = a.base;
            while let Some(TyKind::Adt(b, _)) = base.map(|b| self.raw_kind(b)) {
                extended.entry(*b).or_default().push(DefId(i as u32));
                let hir::Def::Adt(up) = self.hir.def(*b) else {
                    break;
                };
                base = up.base;
            }
        }
        extended
    }

    pub(super) fn class_root(&self, mut d: DefId) -> DefId {
        while let Some(b) = self.adt_def(d).base {
            match self.raw_kind(b) {
                TyKind::Adt(bd, _) => d = *bd,
                _ => ice("base class is not a class type"),
            }
        }
        d
    }

    /// `{ count: u64, value: T }` of `shared<T>`.
    pub(super) fn shared_box(&mut self, inner: TyId) -> AggId {
        super::record::answer("shared_box", inner, |_| self.find_shared_box(inner))
    }

    fn find_shared_box(&mut self, inner: TyId) -> AggId {
        if let Some(&a) = self.lay.boxes.get(&inner) {
            return a;
        }
        let vt = self.ty(inner);
        let a = self.new_agg(format!("shared {}", self.type_name(inner)), &[Ty::U64, vt]);
        self.lay.boxes.insert(inner, a);
        a
    }

    /// Environment layout of closure `def` instantiated with `targs`.
    pub(super) fn env_agg(&mut self, def: DefId, targs: &[TyId]) -> AggId {
        crate::lower::record::answer("env", (def, targs), |_| self.find_env_agg(def, targs))
    }

    fn find_env_agg(&mut self, def: DefId, targs: &[TyId]) -> AggId {
        let key = (def, targs.to_vec());
        if let Some(&a) = self.lay.envs.get(&key) {
            return a;
        }
        let f = self.fn_def(def);
        // A shared cell (`LocalDef::boxed`) is stored as its pointer, like a borrow.
        let caps: Vec<(PassMode, TyId)> = f
            .captures
            .iter()
            .map(|c| match f.body.locals[c.inner.0 as usize].boxed {
                true => (PassMode::Borrow, f.body.locals[c.inner.0 as usize].ty),
                false => (c.mode, f.body.locals[c.inner.0 as usize].ty),
            })
            .collect();
        let name = format!("{} env", f.name);
        // closure.rs `ENV_HEADER`: drop, clone and transfer entries (and a marked function
        // wrapper's own clone entry, with a named function's value after the captures:
        // closure/fn_wrappers.rs).
        let (mut tys, after) = self.wrapper_env_fields(def);
        for (mode, t) in caps {
            let t = self.subst(t, targs);
            self.note_capture(t);
            tys.push(match mode {
                PassMode::Borrow | PassMode::BorrowMut => Ty::Ptr,
                // A value of no size (a literal type, `K` at `"count"`): a byte nothing reads
                // or writes, so the captures keep their field indexes.
                _ if self.ty(t) == Ty::Unit => Ty::U8,
                _ => self.ty(t),
            });
        }
        tys.extend(after);
        let a = self.new_agg(name, &tys);
        self.lay.envs.insert(key, a);
        a
    }
}

#[cfg(test)]
#[path = "union_name_tests.rs"]
mod union_name_tests;
