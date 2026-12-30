//! Hashes of a program's types, functions and declarations, by structure and name
//! ([`super`]'s module docs). The definitions are destructured without `..`: a field added to
//! the HIR fails to build here until it is hashed or skipped with a reason.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::hir::{self, Def, DefId, FnDef, TyId, TyKind};

pub(super) fn finish(x: impl Hash) -> u64 {
    let mut s = DefaultHasher::new();
    x.hash(&mut s);
    s.finish()
}

/// Hashes of (name, hash) pairs, independent of their order.
pub(super) fn unordered(mut items: Vec<(String, u64)>) -> u64 {
    items.sort();
    finish(items)
}

/// Hashes of a program's types (memoized) and definitions.
pub(super) struct Hashing<'p> {
    pub p: &'p hir::Program,
    tys: FxHashMap<TyId, u64>,
}

impl<'p> Hashing<'p> {
    pub fn new(p: &'p hir::Program) -> Self {
        Self {
            p,
            tys: FxHashMap::default(),
        }
    }

    /// A definition's name: what stands for it in a hash.
    pub fn name(&self, d: DefId) -> &'p str {
        match self.p.defs.get(d.0 as usize) {
            Some(Def::Fn(f)) => super::unnumbered(&f.name),
            Some(Def::ExternFn(f)) => &f.name,
            Some(Def::Adt(a)) => &a.name,
            Some(Def::Enum(e)) => &e.name,
            Some(Def::Global(g)) => &g.name,
            Some(Def::Interface(i)) => &i.name,
            Some(Def::Absent) | None => "",
        }
    }

    pub fn names(&self, ds: impl IntoIterator<Item = DefId>) -> Vec<&'p str> {
        ds.into_iter().map(|d| self.name(d)).collect()
    }

    pub fn sorted_names(&self, ds: impl IntoIterator<Item = DefId>) -> Vec<&'p str> {
        let mut names = self.names(ds);
        names.sort_unstable();
        names
    }

    /// The names of the definitions that the types `ts` are made of.
    pub fn names_in(&self, ts: &[TyId]) -> Vec<&'p str> {
        let (mut names, mut seen, mut left) = (vec![], FxHashSet::default(), ts.to_vec());
        while let Some(t) = left.pop() {
            if !seen.insert(t) {
                continue;
            }
            let kind = self.p.types.kind(t);
            if let TyKind::Adt(d, _) | TyKind::Dyn(d, _) | TyKind::Closure(d) = kind {
                names.push(self.name(*d));
            }
            left.extend(crate::types::children(kind));
        }
        names.sort_unstable();
        names.dedup();
        names
    }

    /// Whose the implementation `i` is: the names in its interface and its types.
    pub fn names_of_impl(&self, i: u32) -> Vec<&'p str> {
        let Some(imp) = self.p.impls.get(i as usize) else {
            return vec![];
        };
        let types: Vec<TyId> = [&[imp.ty], &imp.iface_args[..]].concat();
        let mut names = self.names_in(&types);
        names.push(self.name(imp.iface));
        names
    }

    pub fn opt_name(&self, d: Option<DefId>) -> Option<&'p str> {
        d.map(|d| self.name(d))
    }

    pub fn ty(&mut self, t: TyId) -> u64 {
        if let Some(&h) = self.tys.get(&t) {
            return h;
        }
        let mut s = DefaultHasher::new();
        let kind = self.p.types.kind(t);
        std::mem::discriminant(kind).hash(&mut s);
        match kind {
            TyKind::Int(i) => i.hash(&mut s),
            TyKind::Float(f) => f.hash(&mut s),
            TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Error
            | TyKind::Symbol => {}
            TyKind::Adt(d, args) | TyKind::Dyn(d, args) => {
                self.name(*d).hash(&mut s);
                self.tys_into(args, &mut s);
            }
            TyKind::Array(x) | TyKind::Shared(x) | TyKind::Ptr(x) => self.ty(*x).hash(&mut s),
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                (self.ty(*a), self.ty(*b)).hash(&mut s)
            }
            TyKind::Tuple(xs) => self.tys_into(xs, &mut s),
            TyKind::Option(x, n) => (self.ty(*x), n).hash(&mut s),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                rest,
            } => {
                self.tys_into(params, &mut s);
                (self.ty(*ret), self.ty(*throws), rest).hash(&mut s);
            }
            TyKind::Closure(d) => self.name(*d).hash(&mut s),
            TyKind::Param(n) => n.hash(&mut s),
            TyKind::Literal(v) => v.hash(&mut s),
            TyKind::Simd(v) => v.hash(&mut s),
            TyKind::Op(op, args) => {
                op.hash(&mut s);
                self.tys_into(args, &mut s);
            }
        }
        let h = s.finish();
        self.tys.insert(t, h);
        h
    }

    fn tys_into(&mut self, ts: &[TyId], s: &mut DefaultHasher) {
        ts.len().hash(s);
        for &t in ts {
            self.ty(t).hash(s);
        }
    }

    pub fn tys(&mut self, ts: &[TyId]) -> Vec<u64> {
        ts.iter().map(|&t| self.ty(t)).collect()
    }

    pub fn opt_ty(&mut self, t: Option<TyId>) -> Option<u64> {
        t.map(|t| self.ty(t))
    }

    /// Could a value of type `t` be or hold inline an object that code not known where it runs
    /// (a hook, a function value) writes, whatever that code is (`Program::code_written`, which
    /// the declarations fact carries)? A class,
    /// a struct or enum (which may hold one inline), a type parameter, an `any` or interface and
    /// a closure (its captures) could; a class below the top is another object, which the
    /// param's attributes don't describe (velt_vir `code_may_write`).
    fn may_hold_hooked(&self, t: TyId, depth: u32) -> bool {
        if depth > 16 {
            return true;
        }
        match self.p.types.kind(t) {
            TyKind::Adt(d, _) => {
                let class = matches!(self.p.def(*d), Def::Adt(a) if a.kind == hir::AdtKind::Class);
                !class || depth == 0
            }
            TyKind::Array(_) | TyKind::Tuple(_) if self.p.code_writes_values => true,
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => {
                self.may_hold_hooked(*e, depth + 1)
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => {
                self.may_hold_hooked(*a, depth + 1) || self.may_hold_hooked(*b, depth + 1)
            }
            TyKind::Tuple(ts) => ts.iter().any(|e| self.may_hold_hooked(*e, depth + 1)),
            TyKind::Param(_) | TyKind::Dyn(..) | TyKind::Op(..) | TyKind::Closure(_) => true,
            _ => false,
        }
    }

    /// What other code observes of function `d`: its signature as sema finished it, and what the
    /// program's per-function tables say of it.
    pub fn function(&mut self, d: DefId, f: &FnDef) -> u64 {
        let FnDef {
            name: _, // The key of the summary.
            generics,
            params,
            ret,
            is_async,
            is_generator,
            self_ty,
            captures,
            shares_captures,
            let_go,
            body,
            throws,
            span, // Moves with an edit before it; read only to find the function's shape.
        } = f;
        let p = self.p;
        let mut s = DefaultHasher::new();
        generics.hash(&mut s);
        for hir::Param { local, ty, mode } in params {
            // What the body does to the parameter: modifies it, or keeps it in a shared cell; a
            // capture of a `weak` variable holds a slot.
            let local = body.locals.get(local.0 as usize);
            let effects = local.map(|l| (l.mutable, l.boxed, l.weak));
            (self.ty(*ty), mode, effects).hash(&mut s);
        }
        let sig = (self.ty(*ret), self.opt_ty(*throws), self.opt_ty(*self_ty));
        sig.hash(&mut s);
        let changes_held = p.changes_held.contains(&d);
        p.closure_changes.contains_key(&d).hash(&mut s);
        if let Some((alone, changes)) = p.closure_changes.get(&d) {
            alone.hash(&mut s);
            changes.iter().for_each(|(name, _)| name.hash(&mut s));
        }
        // Lowering reads `runs_code` only for a param a hook may write (velt_vir param_attrs.rs
        // `code_may_write`): elsewhere a call of code not known here moves no hash.
        let hookable = (params.iter().map(|p| p.ty))
            .chain(*self_ty)
            .any(|t| self.may_hold_hooked(t, 0));
        let runs_code = hookable && p.runs_code.contains(&d);
        (
            is_async,
            is_generator,
            shares_captures,
            let_go.len(),
            changes_held,
            runs_code,
        )
            .hash(&mut s);
        // `outer` and `inner` are locals of the enclosing function's body and of this one.
        for hir::Capture {
            mode,
            share,
            counted,
            ..
        } in captures
        {
            (mode, share, counted).hash(&mut s);
        }
        let fresh = p.fresh_closures.get(&d).map(|c| match *c {
            hir::FreshClosure::New(t) => (0u8, self.ty(t), 0),
            hir::FreshClosure::Several(t) => (1, self.ty(t), 0),
            hir::FreshClosure::Converts { from, to } => (2, self.ty(from), self.ty(to)),
        });
        fresh.hash(&mut s);
        // What a wrapper sema made stands for: a local of the function making the wrapper (which
        // the wrapper captures; the wrapper is that function's own closure, excused when it is
        // edited), or a module-level function at type arguments.
        let wraps = p.fn_wrappers.get(&d).map(|w| match w {
            hir::FnWrapped::Local(l) => (0u8, l.0 as u64, None, vec![]),
            hir::FnWrapped::Fn(f, args) => (1, 0, Some(self.name(*f)), self.tys(args)),
            hir::FnWrapped::Rest(l) => (2, l.0 as u64, None, vec![]),
            hir::FnWrapped::Method(l) => (7, l.0 as u64, None, vec![]),
            hir::FnWrapped::Hidden(e) => (3, 0, Some(self.name(*e)), vec![]),
            hir::FnWrapped::Entry(h) => (4, 0, Some(self.name(*h)), vec![]),
            hir::FnWrapped::HiddenLocal(l, e) => (5, l.0 as u64, Some(self.name(*e)), vec![]),
            // The entry is a closure of the wrapper's function, named after it.
            hir::FnWrapped::HiddenFn(f, args, _) => (6, 0, Some(self.name(*f)), self.tys(args)),
        });
        wraps.hash(&mut s);
        p.lock_free_callbacks.contains(&d).hash(&mut s);
        p.ends_uncaught.contains(&d).hash(&mut s);
        p.viewless_callbacks.contains(&d).hash(&mut s);
        p.kept_closures.contains(&d).hash(&mut s);
        p.cpu_targets.get(&d).hash(&mut s);
        let shape = p.fn_shapes.get(span);
        let shape = shape.map(|sh| (&sh.name, sh.length, self.opt_name(sh.wraps)));
        shape.hash(&mut s);
        let defaults = (p.arrow_defaults.iter()).filter(|(at, ..)| at == span);
        for (_, i, e) in defaults {
            (i, self.name(*e)).hash(&mut s);
        }
        s.finish()
    }

    fn fields(&mut self, fields: &[hir::FieldDef]) -> Vec<u64> {
        (fields.iter())
            .map(|f| {
                let hir::FieldDef {
                    name,
                    ty,
                    default, // An expression: a declaration change detection sees.
                    optional,
                    private,
                    presence,
                    hidden,
                    cell,
                    weak,
                    declared_only,
                } = f;
                let flags = (
                    optional,
                    private,
                    presence,
                    hidden,
                    cell,
                    weak,
                    declared_only,
                );
                finish((name, self.ty(*ty), default.is_some(), flags))
            })
            .collect()
    }

    /// One definition other than a function: its name and hash.
    pub fn declaration(&mut self, d: &Def) -> Option<(String, u64)> {
        Some(match d {
            Def::Fn(_) | Def::Absent => return None,
            Def::ExternFn(f) => {
                let hir::ExternFnDef {
                    name,
                    symbol,
                    params,
                    ret,
                    is_async,
                    host,
                    c,
                    is_decorator,
                    span: _,
                } = f;
                let sig = (self.tys(params), self.ty(*ret), is_async, is_decorator);
                // `CImport` and `HostImport` hold no ids: their `Debug` text is their content.
                // (HIR contract types without `Hash`: if one gains a `TyId` or `DefId`, hash it
                // here by structure instead. The same holds for `CTy`, `CValue` and `HookSet`.)
                let how = (format!("{host:?}"), format!("{c:?}"));
                (name.clone(), finish((0u8, symbol, sig, how)))
            }
            Def::Adt(a) => (a.name.clone(), self.adt(a)),
            Def::Enum(e) => {
                let hir::EnumDef {
                    name,
                    generics,
                    variants,
                    is_copy,
                    is_union,
                    span: _,
                } = e;
                let variants: Vec<_> = (variants.iter())
                    .map(|v| {
                        let hir::VariantDef {
                            name,
                            payload,
                            discriminant,
                            str_value,
                        } = v;
                        finish((name, self.tys(payload), discriminant, str_value))
                    })
                    .collect();
                (
                    name.clone(),
                    finish((2u8, variants, generics, is_copy, is_union)),
                )
            }
            Def::Interface(i) => {
                let hir::InterfaceDef {
                    name,
                    generics,
                    fields,
                    methods,
                    span: _,
                } = i;
                let methods: Vec<_> = (methods.iter())
                    .map(|m| {
                        let hir::InterfaceMethodDef {
                            name,
                            default,
                            promise,
                            throws,
                        } = m;
                        let default = self.opt_name(*default);
                        finish((name, default, promise, self.opt_ty(*throws)))
                    })
                    .collect();
                let fields = self.fields(fields);
                (name.clone(), finish((3u8, generics, fields, methods)))
            }
            Def::Global(g) => {
                let hir::GlobalDef {
                    name,
                    ty,
                    init: _, // An expression: a declaration change detection sees.
                    span: _,
                    is_slot,
                    c_const,
                    c_global,
                    weak,
                } = g;
                // `CConst` and `CGlobal` hold no ids.
                let c = format!("{c_const:?}{c_global:?}");
                (name.clone(), finish((4u8, self.ty(*ty), is_slot, c, weak)))
            }
        })
    }

    fn adt(&mut self, a: &hir::AdtDef) -> u64 {
        let hir::AdtDef {
            name: _,
            kind,
            generics,
            fields,
            is_copy,
            declared_struct,
            c_struct,
            c_type,
            absent: _,
            private_fields,
            opaque,
            base,
            inherited_inits,
            ctor,
            dispose,
            to_string,
            to_json,
            inspect,
            accessors,
            vtable,
            span: _,
        } = a;
        let flags = (is_copy, declared_struct, c_struct, c_type);
        let more = (private_fields, opaque);
        let hooks = [ctor, dispose, to_string, to_json, inspect].map(|h| self.opt_name(*h));
        // Where each inherited initializer runs; the initializer is a declaration.
        let inits: Vec<_> = (inherited_inits.iter())
            .map(|i| (i.field, i.depth, i.at))
            .collect();
        let shape = (
            format!("{kind:?}"),
            generics,
            self.fields(fields),
            flags,
            more,
        );
        let base = self.opt_ty(*base);
        let vtable = self.names(vtable.iter().copied());
        let accessors: Vec<_> = (accessors.iter())
            .map(|x| (x.name.as_str(), x.get, x.set))
            .collect();
        finish((1u8, shape, base, hooks, inits, vtable, accessors))
    }

    /// A decorator's constant argument, with enum members named.
    pub fn tree(&self, t: &hir::ConstTree, s: &mut DefaultHasher) {
        use hir::ConstTree as C;
        std::mem::discriminant(t).hash(s);
        match t {
            C::Null | C::Undefined => {}
            C::Bool(b) => b.hash(s),
            C::Int(i) => i.hash(s),
            C::Float(f) => f.hash(s),
            C::Str(x) => x.hash(s),
            C::Array(xs) => {
                xs.len().hash(s);
                xs.iter().for_each(|x| self.tree(x, s));
            }
            C::Object(fields) => {
                fields.len().hash(s);
                for (k, v) in fields {
                    k.hash(s);
                    self.tree(v, s);
                }
            }
            C::EnumMember(d, i) => (self.name(*d), i).hash(s),
        }
    }
}
