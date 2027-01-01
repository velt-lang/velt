//! Monomorphic types: substitution of generic parameters, the HIR type → VIR type mapping, and
//! type properties lowering needs (drop glue required, display names).
//!
//! Representation (layouts in layout.rs):
//! - ints/floats/bool → scalars (`isize`/`usize` = `I64`/`U64`); `string` → `Agg(STR_AGG)`;
//! - literal types (`"circle"`) → nothing (zero-sized, like `void`);
//! - struct / anon / tuple → inline aggregate; class → `Ptr` to a heap object;
//! - numeric / string enum (no variant has a payload) → `I64` discriminant (string enums: the
//!   member index); unions → tagged aggregate (tag `u32` = variant index, then the payload);
//! - `T | null` → `Ptr` (null = none) when `T` is a class, `shared<T>`, `symbol` or a C pointer
//!   (`Ptr<T>`, #3094; type_kinds.rs `has_null_niche`), else `{ bool, T }`;
//! - `Result<T, E>` → tagged aggregate (tag `u8`: 0 = Ok, 1 = Err);
//! - `T[]` → `{ ptr, len: u64, cap: u64 }`; `shared<T>` → `Ptr` to `{ count: u64, value: T }`;
//! - `Promise<T>` (a promise *value*: stored, passed, not awaited in place) → `Ptr` to a heap
//!   future (`VeltFut*`, result at +16; rt_abi_async.md), dropped through its header (`f->drop(f)`);
//! - function values and closures → `{ code: ptr, env: ptr }`; interface values → `{ data, vtable }`.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_sema::hir::{self, set_flags, AdtKind, DefId, Nothing, TyId, TyKind};

use super::record::Say;
use super::scalar_ty::scalar_ty;
use super::{ice, Cx};
use crate::vir::Ty;

impl<'h> Cx<'h> {
    /// Errors for `nothing_clashes`, one per function.
    pub(super) fn nothing_clash_diagnostics(&self) -> Vec<velt_common::Diagnostic> {
        let mut seen = FxHashSet::default();
        let mut out = vec![];
        for d in &self.nothing_clashes {
            if !seen.insert(*d) {
                continue;
            }
            let (name, span) = match d.map(|d| self.hir.def(d)) {
                Some(hir::Def::Fn(f)) => (f.name.rsplit("::").next().unwrap_or(&f.name), f.span),
                _ => ("the program", velt_common::Span::DUMMY),
            };
            out.push(
                velt_common::Diagnostic::error(
                    format!("an instance of `{name}` would hold both `null` and `undefined` in one value, which is not supported yet (#930)"),
                    span,
                )
                .with_note("a type argument with one nothing (`T | undefined`) meets an option with the other (`T | null`) in this code"),
            );
        }
        out
    }

    /// The kind of `t`, with a `T | null | undefined` seen as what its value is: an option of
    /// a `T | null` whose own nothing is `undefined` (hir_encodings.md "Undefined"), so glue
    /// and layout treat it as two nested options.
    pub(super) fn kind(&self, t: TyId) -> TyKind {
        match self.types.kind(t) {
            TyKind::Param(n) if *n >= super::shape::SHAPE_BASE => ice("a placeholder's kind"),
            TyKind::Option(_, Nothing::Both) => {
                let mid = self
                    .types
                    .payload(t)
                    .expect("ICE: option without a payload");
                TyKind::Option(mid, Nothing::Undefined)
            }
            k => k.clone(),
        }
    }

    pub(super) fn intern(&mut self, k: TyKind) -> TyId {
        let k = self.tuple_rest_fixed(k);
        // `TyTable::intern` makes an option of an option one option; a `U | null` of a `U`
        // that allows `undefined` would lose one nothing (issue #930): report it.
        if let TyKind::Option(e, n) = &k {
            if matches!(self.raw_kind(*e), TyKind::Option(_, m) if n.has_null() && m.has_undefined() && m != n)
                && !self.keeps_nothings_apart()
            {
                self.nothing_clashes.push(self.cur_def);
            }
        }
        self.types.intern(k)
    }

    /// Is the type being made part of the prelude `Map` or `Record` (a function of theirs being
    /// built, or a map's field types)? Their `V | null` entry slots tell a deleted entry from
    /// a live one by the map's index where `V` holds a nothing (`holdsNull`), so a
    /// `V` that allows `undefined` keeps its values (velt_sema `undefined_args`).
    fn keeps_nothings_apart(&self) -> bool {
        if self.map_fields > 0 {
            return true;
        }
        let Some(d) = self.cur_def else { return false };
        match self.hir.def(d) {
            hir::Def::Fn(f) => [
                concat!(velt_common::std_module!(prelude_map), "::"),
                concat!(velt_common::std_module!(prelude_map_utf8), "::"),
                concat!(velt_common::std_module!(prelude_record), "::"),
                concat!(velt_common::std_module!(prelude_record_walk), "::"),
                velt_common::std_dir!(lang_map),
            ]
            .iter()
            .any(|m| f.name.starts_with(m)),
            _ => false,
        }
    }

    /// Replace `TyKind::Param(n)` by `targs[n]` throughout `t`, with anonymous object types in
    /// their canonical form (`canon`).
    pub(super) fn subst(&mut self, t: TyId, targs: &[TyId]) -> TyId {
        let t = self.subst_raw(t, targs);
        self.canon(t)
    }

    /// `t` with every anonymous object type replaced by the one type of its shape (field names
    /// and canonical field types, in order). Substitution makes several types of one shape:
    /// `{ a: U }` at `U = string` is the generic anonymous def applied to `[string]`, while a
    /// written `{ a: string }` is a def of its own. Sema canonicalizes the types it computes
    /// (velt_sema `anon.rs`), but instantiating a generic body happens here. The type of a shape
    /// is sema's concrete def of it when there is one, else the first one seen. A concrete def
    /// is one of the forms too: its fields may name a generic instance that has a concrete def
    /// (`{ b: Box<number> | null }` beside a written `{ v: number }`). One layout: one type.
    pub(super) fn canon(&mut self, t: TyId) -> TyId {
        super::record::answer("canon", t, |_| self.find_canon(t))
    }

    fn find_canon(&mut self, t: TyId) -> TyId {
        if let Some(c) = self.anon.memo.get(t) {
            return c;
        }
        if self.is_ph(t) {
            return t;
        }
        let c = |cx: &mut Self, x: TyId| cx.find_canon(x);
        let k = match self.kind(t) {
            TyKind::Adt(d, args) => TyKind::Adt(d, args.iter().map(|&a| c(self, a)).collect()),
            TyKind::Dyn(d, args) => TyKind::Dyn(d, args.iter().map(|&a| c(self, a)).collect()),
            TyKind::Op(o, args) => {
                let op = TyKind::Op(o, args.iter().map(|&a| c(self, a)).collect());
                let op = self.intern(op);
                let out = if self.mentions_params(op) {
                    op
                } else {
                    let r = self.reduce_op(op);
                    self.find_canon(r)
                };
                self.anon.memo.insert(t, out);
                return out;
            }
            TyKind::Array(e) => TyKind::Array(c(self, e)),
            TyKind::Map(k, v) => TyKind::Map(c(self, k), c(self, v)),
            TyKind::Tuple(es) => TyKind::Tuple(es.iter().map(|&a| c(self, a)).collect()),
            TyKind::Option(e, n) => TyKind::Option(c(self, e), n),
            TyKind::Result(a, b) => TyKind::Result(c(self, a), c(self, b)),
            TyKind::Promise(v, e) => {
                let (v, e) = (c(self, v), c(self, e));
                self.promise_type(v, e)
            }
            TyKind::Shared(e) => TyKind::Shared(c(self, e)),
            TyKind::Ptr(e) => TyKind::Ptr(c(self, e)),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            } => {
                let of = |cx: &mut Self, throws| TyKind::FnPtr {
                    params: params.iter().map(|&a| c(cx, a)).collect(),
                    ret: c(cx, ret),
                    throws,
                    rest,
                };
                let throws = c(self, throws);
                let k = of(self, throws);
                // One type for the values that throw nothing, whatever theirs says (can_throw/).
                match self.is_never(throws) || self.mentions_params(t) {
                    true => k,
                    false => {
                        let typed = self.intern(k.clone());
                        match self.value_throws(typed) {
                            true => k,
                            false => {
                                let never = self.intern(TyKind::Never);
                                of(self, never)
                            }
                        }
                    }
                }
            }
            _ => {
                self.anon.memo.insert(t, t);
                return t;
            }
        };
        let mut out = self.intern(k);
        if let TyKind::Adt(d, args) = self.kind(out) {
            let anon = match self.hir.def(d) {
                hir::Def::Adt(a) if a.kind == AdtKind::Anon => Some(a),
                _ => None,
            };
            if let Some(t) = self.recursive_shape(d, &args, out) {
                out = t;
            } else if let Some(a) = anon.filter(|_| !self.reaches_itself(d)) {
                // The optional and presence flags are part of the shape: `{ a?: T }` and
                // `{ a: T | null }` print and serialize differently, and `{ a?: T | null }` also
                // has a presence flag in its layout.
                let fields: Vec<(String, TyId, bool, bool)> = a
                    .fields
                    .iter()
                    .map(|f| (f.name.clone(), f.ty, f.optional, f.presence))
                    .collect();
                let key: Vec<(String, TyId, bool, bool)> = fields
                    .into_iter()
                    .map(|(n, ft, opt, presence)| {
                        let ft = self.subst_raw(ft, &args);
                        (n, self.find_canon(ft), opt, presence)
                    })
                    .collect();
                out = match self.concrete_anon(&key) {
                    Some(dc) => self.intern(TyKind::Adt(dc, vec![])),
                    None => {
                        super::module_state::waves::wave_chose(
                            "shape",
                            &key,
                            self.anon.reps.contains_key(&key),
                        );
                        *self.anon.reps.entry(key).or_insert(out)
                    }
                };
            } else if let Some(u) = self.canon_union(d, &args) {
                out = u;
            }
        }
        self.anon.memo.insert(t, out);
        out
    }

    /// Does anonymous def `d` reach itself through the fields of object types
    /// (`interface List<T> { tail?: List<T> }`, #376)? Its instances stay as they are, as in
    /// sema (velt_sema `anon.rs`): canonicalizing one would canonicalize its own fields without
    /// end.
    pub(super) fn reaches_itself(&mut self, d: DefId) -> bool {
        if let Some(&r) = self.anon.recursive.get(&d) {
            return r;
        }
        let hir = self.hir;
        let fields = |x: DefId| match hir.def(x) {
            hir::Def::Adt(a) if a.kind == AdtKind::Anon => a.fields.iter().map(|f| f.ty).collect(),
            hir::Def::Enum(e) if e.is_union => e.variants.iter().map(|v| v.payload[0]).collect(),
            _ => vec![],
        };
        let mut seen = FxHashSet::default();
        let mut stack: Vec<TyId> = fields(d);
        let mut found = false;
        while let Some(t) = stack.pop() {
            if !seen.insert(t) {
                continue;
            }
            match self.kind(t) {
                TyKind::Adt(x, _) if x == d => {
                    found = true;
                    break;
                }
                TyKind::Adt(x, args) | TyKind::Dyn(x, args) => {
                    stack.extend(fields(x));
                    stack.extend(args);
                }
                TyKind::Tuple(es) | TyKind::Op(_, es) => stack.extend(es),
                TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => stack.push(e),
                TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                    stack.extend([a, b]);
                }
                TyKind::FnPtr {
                    params,
                    ret,
                    throws,
                    ..
                } => {
                    stack.extend(params);
                    stack.extend([ret, throws]);
                }
                _ => {}
            }
        }
        self.anon.recursive.insert(d, found);
        found
    }

    /// The type deferred type `op` (concrete arguments) reduces to: sema's entry for it
    /// (`hir::Program::type_ops`), looked up as written or with canonical arguments. Sema
    /// reduces every one an instantiation reaches, except for a generic function value at other
    /// type arguments than its function's: an error, never a guessed layout.
    pub(super) fn reduce_op(&mut self, op: TyId) -> TyId {
        if let Some(&r) = self.hir.type_ops().get(&op) {
            return r;
        }
        if self.anon.ops.is_none() {
            let mut keys: Vec<(TyId, TyId)> = super::record::table(|o| {
                self.hir.type_ops().all(o).map(|(k, v)| (*k, *v)).collect()
            });
            keys.sort_unstable_by_key(|(k, _)| k.0);
            let mut by_canon = FxHashMap::default();
            for (k, v) in keys {
                let TyKind::Op(o, args) = self.kind(k) else {
                    continue;
                };
                let args = args.iter().map(|a| self.canon(*a)).collect();
                let ck = self.intern(TyKind::Op(o, args));
                by_canon.insert(ck, v);
            }
            self.anon.ops = Some(by_canon);
        }
        let TyKind::Op(o, args) = self.kind(op) else {
            return op;
        };
        let args = args.iter().map(|a| self.canon(*a)).collect();
        let ck = self.intern(TyKind::Op(o, args));
        match self.anon.ops.as_ref().and_then(|m| m.get(&ck)) {
            Some(&r) => r,
            // A value of a generic function type called at type arguments its function wasn't
            // checked for: reported when lowering ends (`unreduced_diagnostics`).
            None => {
                self.unreduced.push(op);
                self.intern(TyKind::Unit)
            }
        }
    }

    /// `look`, which only asks: for a whole table of the program, not for code. A type it can't
    /// reduce is no error (`Cx::unreduced`), and [`Self::canon`] forgets what it made of it and the
    /// shapes with it, so that code which has the type gets its error, and no other code does.
    pub(super) fn asking<T>(&mut self, look: impl FnOnce(&mut Self) -> T) -> T {
        let (mark, known) = (self.unreduced.len(), self.anon.without_ops());
        let out = look(self);
        if self.unreduced.len() > mark {
            self.unreduced.truncate(mark);
            let ops = self.anon.ops.take();
            self.anon = AnonShapes { ops, ..known };
        }
        out
    }

    /// VIR type of a concrete HIR type. `Unit` and `Never` map to `Ty::Unit` (no value), and
    /// an option of such a type to `Bool`.
    pub(super) fn ty(&mut self, t: TyId) -> Ty {
        let t = self.ph_rep(t);
        if let Some(ty) = scalar_ty(self.raw_kind(t)) {
            return ty;
        }
        match *self.raw_kind(t) {
            // The address of a symbol record (rt_abi.md "Symbols"), never null.
            TyKind::Symbol => Ty::Ptr,
            // A C pointer (#3094), never `NULL`: `Ptr<T> | null` is the same word, 0 for `null`.
            TyKind::Ptr(_) => Ty::Ptr,
            TyKind::Simd(_) => Ty::V128,
            _ if self.boxed(t) => Ty::Ptr,
            TyKind::Adt(d, _) => match self.hir.def(d) {
                hir::Def::Adt(a) if a.kind == AdtKind::Class => Ty::Ptr,
                hir::Def::Adt(_) => Ty::Agg(self.value_agg(t)),
                hir::Def::Enum(_) if self.is_c_like_enum(d) => Ty::I64,
                hir::Def::Enum(_) => Ty::Agg(self.value_agg(t)),
                _ => ice("type refers to a non-type definition"),
            },
            TyKind::Option(..) => {
                // Of `T | null | undefined` the `T | null`, as `kind` has it.
                let inner =
                    (self.types.payload(t)).unwrap_or_else(|| ice("an option without a payload"));
                if self.has_null_niche(inner) {
                    Ty::Ptr
                } else if self.ty(inner) == Ty::Unit {
                    // No payload to store (`void`, `never`, a literal): the option is its present
                    // flag.
                    Ty::Bool
                } else {
                    Ty::Agg(self.value_agg(t))
                }
            }
            TyKind::Tuple(_) | TyKind::Result(..) => Ty::Agg(self.value_agg(t)),
            TyKind::Array(_) => Ty::Agg(self.array_agg()),
            TyKind::Shared(_) | TyKind::Promise(..) => Ty::Ptr,
            TyKind::FnPtr { .. } | TyKind::Closure(_) => Ty::Agg(self.closure_agg()),
            TyKind::Dyn(..) => Ty::Agg(self.dyn_agg()),
            TyKind::Op(hir::TyOp::ErrSite(_), _) => {
                ice("an error-set variable reached lowering: sema replaces every one by its set")
            }
            ref k => ice(format_args!("type {k:?} cannot be lowered")),
        }
    }

    /// Does a value of this type own resources that must be released (drop glue)?
    pub(super) fn needs_drop(&mut self, t: TyId) -> bool {
        crate::lower::record::answer("needs_drop", t, |_| self.find_needs_drop(t))
    }

    fn find_needs_drop(&mut self, t: TyId) -> bool {
        let t = self.ph_rep(t);
        if let Some(&b) = self.lay.drop_memo.get(&t) {
            return b;
        }
        // Provisional answer for recursive types (a type reached again through itself).
        self.lay.drop_memo.insert(t, false);
        let b = match self.kind(t) {
            // (The options of an error, in a program that gives none a `cause`.)
            TyKind::Adt(d, _) if self.never_made_def(d) => false,
            _ if self.boxed(t) => true,
            TyKind::Str
            | TyKind::Array(_)
            | TyKind::Shared(_)
            | TyKind::Promise(..)
            | TyKind::FnPtr { .. }
            | TyKind::Dyn(..) => true,
            // A closure without captures has a counted env too in a program that compares
            // functions (closure.rs `identity_closure`): a generic closure's boxed value does.
            TyKind::Closure(d) => self.closure_env_is_heap(d) || self.fn_identity(),
            TyKind::Adt(..) if self.is_class(t) => true,
            TyKind::Adt(d, _) if self.dispose_of(d).is_some() => true,
            TyKind::Adt(..) | TyKind::Tuple(_) | TyKind::Result(..) => {
                self.part_types(t).into_iter().any(|p| self.needs_drop(p))
            }
            TyKind::Option(e, _) => self.needs_drop(e),
            _ => false,
        };
        self.lay.drop_memo.insert(t, b);
        b
    }

    /// Every component type stored inline in a value of `t` (fields, payloads, elements).
    pub(super) fn part_types(&mut self, t: TyId) -> Vec<TyId> {
        match self.kind(t) {
            TyKind::Adt(d, args) => match self.hir.def(d) {
                hir::Def::Adt(a) => {
                    // A struct / object value stores a presence flag per `presence` field after
                    // its fields (`hir::FieldDef::presence`, `presence_slot`).
                    let flags = a.fields.iter().filter(|f| f.presence).count();
                    let mut tys = self.adt_field_tys(t);
                    if flags > 0 && a.kind != AdtKind::Class {
                        let b = self.intern(TyKind::Bool);
                        tys.extend(std::iter::repeat_n(b, flags));
                    }
                    // Then the object's key order, when its type's is each object's own
                    // (`order_slot`).
                    if self.per_object(d) && a.kind != AdtKind::Class {
                        tys.push(self.intern(TyKind::Int(hir::IntTy::U64)));
                    }
                    // Then the keys its type lacks, when it keeps them (extra_keys.rs).
                    if let Some(e) = self.extras_part(t) {
                        tys.push(e);
                    }
                    tys
                }
                hir::Def::Enum(e) => {
                    let tys: Vec<TyId> =
                        e.variants.iter().flat_map(|v| v.payload.clone()).collect();
                    tys.into_iter().map(|p| self.subst(p, &args)).collect()
                }
                _ => vec![],
            },
            TyKind::Tuple(es) => es,
            TyKind::Result(a, b) => vec![a, b],
            TyKind::Option(e, _) => vec![e],
            _ => vec![],
        }
    }

    /// Type of field `index` of an object type or tuple.
    pub(super) fn member_ty(&mut self, t: TyId, index: u32) -> TyId {
        match self.raw_kind(t) {
            TyKind::Tuple(es) => es[index as usize],
            _ => self.fields_of(t)[index as usize],
        }
    }

    /// The VIR field index of the presence flag of field `i` of struct / object type `t`, if
    /// that field keeps one (`hir::FieldDef::presence`): after the stored fields, in field order.
    pub(super) fn presence_slot(&mut self, t: TyId, i: u32) -> Option<u32> {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return None;
        };
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return None;
        };
        if a.kind == AdtKind::Class || !a.fields.get(i as usize)?.presence {
            return None;
        }
        if let Some(slots) = self.lay.presence.get(&t) {
            return slots.get(i as usize).copied().flatten();
        }
        // All of the type's at once: a literal asks for each field.
        let stored = self
            .adt_field_tys(t)
            .into_iter()
            .filter(|&f| !self.is_unit(f))
            .count() as u32;
        let flags = stored..;
        let slots = a.fields.iter().scan(flags, |flags, f| {
            Some(f.presence.then(|| flags.next()).flatten())
        });
        let slots: std::rc::Rc<[Option<u32>]> = slots.collect();
        self.lay.presence.insert(t, slots.clone());
        slots.get(i as usize).copied().flatten()
    }

    /// The VIR field index of the flag every store of field `i` of a `t` sets: the presence flag of an
    /// optional field, or the flag of a class's field that a constructor may find unassigned
    /// (velt_sema `set_flags`).
    pub(super) fn written_slot(&mut self, t: TyId, i: u32) -> Option<u32> {
        self.presence_slot(t, i).or_else(|| self.set_slot(t, i))
    }

    /// The VIR field index of the flag beside field `i` of the class `t` (velt_sema `set_flags`).
    pub(super) fn set_slot(&mut self, t: TyId, i: u32) -> Option<u32> {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return None;
        };
        let hir = self.hir;
        let hir::Def::Adt(a) = hir.def(d) else {
            return None;
        };
        if a.kind != AdtKind::Class {
            return None;
        }
        // Few classes have a flag at all.
        let flags = || (a.fields.iter().enumerate()).filter(|(_, f)| set_flags::is_flag(&f.name));
        flags().next()?;
        let name = set_flags::flag_name(&a.fields.get(i as usize)?.name);
        let k = flags().find(|(_, f)| f.name == name)?.0;
        Some(self.vir_field(t, k as u32))
    }

    /// The VIR field index of the key order word of a struct / object value of `t`, when its
    /// type's key order is each object's own (`key_order.rs`): after the presence flags; a class
    /// object's, after its header (class_order.rs).
    pub(super) fn order_slot(&mut self, t: TyId) -> Option<u32> {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return None;
        };
        if self.is_class(t) {
            return self.class_word_index(t);
        }
        if !self.per_object(d) {
            return None;
        }
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return None;
        };
        let flags = a.fields.iter().filter(|f| f.presence).count() as u32;
        let stored = self
            .adt_field_tys(t)
            .into_iter()
            .filter(|&f| !self.is_unit(f))
            .count() as u32;
        Some(stored + flags)
    }

    /// Field types of a struct/class/anon instance, substituted with its type args.
    pub(super) fn adt_field_tys(&mut self, t: TyId) -> Vec<TyId> {
        self.fields_of(t).to_vec()
    }

    /// [`adt_field_tys`](Self::adt_field_tys), worked out once: every field place asks.
    pub(super) fn fields_of(&mut self, t: TyId) -> std::rc::Rc<[TyId]> {
        super::record::answer_as(
            "fields_of",
            t,
            |_| {
                if let Some(known) = self.lay.fields_of.get(&t).cloned() {
                    // Another answer by now would be a wrong layout.
                    debug_assert!(
                        *known == *self.find_fields_of(t),
                        "ICE: the field types of a type changed in a pass"
                    );
                    return known;
                }
                let clashes = self.nothing_clashes.len();
                let tys: std::rc::Rc<[TyId]> = self.find_fields_of(t).into();
                // Whoever asks for a type whose nothings clash has the error noted, but the
                // prelude's maps, which keep them apart: neither answers for the others. What a
                // placeholder stands for is noted by who asks, too. An overload set's go by which
                // sets' functions are read (`Boxing::set_fns`): `close_boxing` asks under the next
                // pass's answers. Nothing else here goes by `boxing`.
                if self.nothing_clashes.len() == clashes
                    && !self.keeps_nothings_apart()
                    && !self.mentions_ph(t)
                    && !self.is_overload_set(t)
                {
                    self.lay.fields_of.insert(t, tys.clone());
                }
                tys
            },
            |tys| tys.as_ref().say(),
        )
    }

    fn find_fields_of(&mut self, t: TyId) -> Vec<TyId> {
        let TyKind::Adt(d, args) = self.kind(t) else {
            ice("field types of a non-ADT type")
        };
        let a = self.adt_def(d);
        let map = (a.name == "Map" || a.name.ends_with("::Map"))
            && a.fields.get(2).is_some_and(|f| f.name == "entryValues");
        // An `Atomic<string>`'s word points to a box holding the string (atomic_str.rs).
        if args.len() == 1
            && matches!(self.kind(self.ph_rep(args[0])), TyKind::Str)
            && super::atomic::is_atomic(self, d)
        {
            return vec![self.intern(TyKind::Shared(args[0]))];
        }
        let tys: Vec<TyId> = a.fields.iter().map(|f| f.ty).collect();
        self.map_fields += u32::from(map);
        let mut out: Vec<TyId> = tys.into_iter().map(|f| self.subst(f, &args)).collect();
        self.map_fields -= u32::from(map);
        self.drop_unread_set_fn(t, &mut out);
        out
    }

    /// Payload types of enum variant `v` of the concrete enum type `t`.
    pub(super) fn variant_tys(&mut self, t: TyId, v: u32) -> Vec<TyId> {
        match self.kind(t) {
            TyKind::Adt(d, args) => {
                let Some(var) = self.enum_def(d).variants.get(v as usize) else {
                    ice(format_args!("variant {v} of a union with fewer: a pattern made for another shape of the type (an error-set variable left in it?)"))
                };
                let tys = var.payload.clone();
                tys.into_iter().map(|p| self.subst(p, &args)).collect()
            }
            TyKind::Result(a, b) => vec![if v == 0 { a } else { b }],
            k => ice(format_args!("variant of non-enum type {k:?}")),
        }
    }

    pub(super) fn is_never(&self, t: TyId) -> bool {
        matches!(self.raw_kind(t), TyKind::Never)
    }

    /// A concrete error type, `None` when nothing can be thrown: `Never`, or a union (built by
    /// substituting into a generic union) whose members are all empty.
    pub(super) fn error_ty(&mut self, t: Option<TyId>) -> Option<TyId> {
        let t = t?;
        if self.is_never(t) {
            return None;
        }
        if self.is_union(t) {
            let TyKind::Adt(d, _) = self.kind(t) else {
                return Some(t);
            };
            let n = self.enum_def(d).variants.len() as u32;
            let empty = (0..n).all(|v| {
                let p = self.variant_tys(t, v)[0];
                self.error_ty(Some(p)).is_none()
            });
            return (!empty).then_some(t);
        }
        Some(t)
    }

    pub(super) fn is_unit(&mut self, t: TyId) -> bool {
        self.ty(t) == Ty::Unit
    }

    /// The JS error class standard library class `d` stands for (`TypeError` for `UrlError`):
    /// the prelude `error` class other than `Error` it extends, when declared outside the
    /// prelude's `error` module.
    pub(super) fn std_error_class(&self, d: DefId) -> Option<String> {
        const ERRORS: &str = concat!(velt_common::std_module!(prelude_error), "::");
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return None;
        };
        if !a
            .name
            .starts_with(velt_common::std_modules::CANONICAL_PREFIX)
            || a.name.starts_with(ERRORS)
        {
            return None;
        }
        let TyKind::Adt(p, _) = self.raw_kind(a.base?) else {
            return None;
        };
        let hir::Def::Adt(pa) = self.hir.def(*p) else {
            return None;
        };
        let base = pa.name.strip_prefix(ERRORS)?;
        (base != "Error").then(|| base.to_string())
    }

    /// Short display name of a type (`Uncaught <Type>`, `Name { ... }` when printing).
    pub(super) fn type_name(&self, t: TyId) -> String {
        let full = match self.raw_kind(t) {
            TyKind::Adt(d, _) | TyKind::Dyn(d, _) => match self.hir.def(*d) {
                hir::Def::Adt(a) => a.name.clone(),
                hir::Def::Enum(e) => e.name.clone(),
                hir::Def::Interface(i) => super::keys::shown_name(&i.name).to_string(),
                _ => "?".into(),
            },
            TyKind::Str => "string".into(),
            TyKind::Bool => "boolean".into(),
            TyKind::Symbol => "symbol".into(),
            TyKind::Simd(s) => s.name().into(),
            TyKind::Int(_) | TyKind::Float(_) => "number".into(),
            // Spelled without intern indices: aggregate names must not change with unrelated
            // edits either (`velt dev` compares layouts across versions by name).
            _ => return self.type_key(t),
        };
        // An object type without a name is spelled by its fields: cut at the last `:` it would share
        // its name with every other that ends alike, and `velt dev` take one for the other.
        let spelled = full.contains('{');
        match full.rfind([':', '.', '/']).filter(|_| !spelled) {
            Some(i) => full[i + 1..].to_string(),
            None => full,
        }
    }

    pub(super) fn str_ty(&mut self) -> TyId {
        self.intern(TyKind::Str)
    }
}

/// A field of a shape: its name, canonical type, and optional and presence flags.
pub(super) type ShapeField = (String, TyId, bool, bool);

/// Canonical anonymous object types (`Cx::canon`).
#[derive(Default)]
pub(super) struct AnonShapes {
    pub(super) memo: super::ty_memo::TyMemo,
    /// The type of each shape that sema has no concrete def for.
    reps: FxHashMap<Vec<(String, TyId, bool, bool)>, TyId>,
    /// The same for unions, by sorted member list.
    pub(super) union_reps: FxHashMap<Vec<TyId>, TyId>,
    /// Anonymous defs that reach themselves through fields (`Cx::reaches_itself`).
    recursive: FxHashMap<DefId, bool>,
    /// The generic instances that reach themselves, by shape (`Cx::recursive_shape`).
    pub(super) recursive_shapes: FxHashMap<Vec<ShapeField>, TyId>,
    /// `hir::Program::type_ops` by canonical arguments (`Cx::reduce_op`), built on first miss.
    ops: Option<FxHashMap<TyId, TyId>>,
}

impl AnonShapes {
    /// Is there a type for the shape `key` that sema had no definition for?
    pub(super) fn stands_for(&self, key: &Vec<ShapeField>) -> bool {
        self.reps.contains_key(key)
    }

    /// A copy, but of `ops`: sema's types, which no question changes.
    fn without_ops(&self) -> AnonShapes {
        AnonShapes {
            memo: self.memo.clone(),
            reps: self.reps.clone(),
            union_reps: self.union_reps.clone(),
            recursive: self.recursive.clone(),
            recursive_shapes: self.recursive_shapes.clone(),
            ops: None,
        }
    }
}

/// The name of a union view's variant (velt_sema `union_views.rs`).
pub(super) const UNION_VIEW_VARIANT: &str = "<view>";

#[cfg(test)]
#[path = "types_tests.rs"]
mod tests;
