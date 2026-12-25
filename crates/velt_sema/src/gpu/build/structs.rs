//! Values of the program's `struct`s: made whole, read by field, passed and returned. Nobody can
//! change a field of one, so a copy is the struct itself, on both sides. An object of an interface,
//! a type or a class is none: a write through one name shows through another.

use velt_common::{Diagnostic, Span};

use super::vectors::loaded;
use super::{Builder, Reported, Slot, Val, R};
use crate::defs::DefInfo;
use crate::gpu::ir::{self, Expr, FuncId, Lit, StmtKind, StructId, Ty};
use crate::hir::{self, Callee, Def, DefId, ExprKind as H, Intrinsic, PatKind, TyId, TyKind};

impl Builder<'_, '_> {
    /// The struct `t`, a type without the function's type parameters, when a graphics card can
    /// hold one: of numbers, `bool`s and such structs.
    pub(super) fn struct_id(&mut self, t: TyId) -> Option<StructId> {
        if let Some(done) = self.structs.get(&t) {
            return *done;
        }
        let fields = self.struct_fields(t)?;
        // One that holds itself is an error of the types, and none here.
        self.structs.insert(t, None);
        let mut made = vec![];
        for (name, ty) in fields {
            made.push((name, self.plain_ty(ty)?));
        }
        // No language of a graphics card has an empty one.
        if made.is_empty() {
            return None;
        }
        let (name, span) = match self.cx.ty.kind(t) {
            TyKind::Adt(d, _) => self.cx.adt(*d).map(|a| (a.name.clone(), a.span))?,
            _ => return None,
        };
        let id = StructId(self.program.structs.len());
        let forms = self.program.in_struct(&made);
        self.program.structs.push(ir::Struct {
            name,
            fields: made,
            forms,
            span,
        });
        self.structs.insert(t, Some(id));
        Some(id)
    }

    /// The fields of `t`, declared with `struct`.
    fn struct_fields(&mut self, t: TyId) -> Option<Vec<(String, TyId)>> {
        if !self.cx.declared_struct(t) {
            return None;
        }
        let TyKind::Adt(d, args) = self.cx.ty.kind(t).clone() else {
            return None;
        };
        let fields: Vec<(String, TyId)> = (self.cx.adt(d)?.fields.iter())
            .map(|f| (f.name.clone(), f.ty))
            .collect();
        let with_args = |(name, ty)| (name, self.cx.subst(ty, &args));
        Some(fields.into_iter().map(with_args).collect())
    }

    /// The name of a `bool` in a struct, or in one it holds.
    pub(super) fn bool_field(&self, t: Ty) -> Option<String> {
        if matches!(t, Ty::Bools(_)) {
            return Some("x".into());
        }
        let Ty::Struct(s) = t else {
            return None;
        };
        let fields = &self.program.structs[s.0].fields;
        (fields.iter()).find_map(|(name, t)| match t {
            Ty::Bool => Some(name.clone()),
            t => self.bool_field(*t).map(|inner| format!("{name}.{inner}")),
        })
    }

    /// `gpuCode` describes the structs that the marked function `d` takes as bytes a library copies:
    /// an error for one with a `bool`, which is a byte here and has no place in a block there.
    pub(super) fn no_bool_in_block(&mut self, d: DefId, func: FuncId) -> R<()> {
        if !self.cx.gpu.calls.iter().any(|c| c.0 == d) {
            return Ok(());
        }
        let Some(Def::Fn(def)) = &self.cx.defs[d.0 as usize] else {
            return Ok(());
        };
        let params: Vec<(TyId, Span)> = (def.params.iter())
            .filter(|p| !self.is_bound(p.ty))
            .map(|p| (p.ty, def.body.locals[p.local.0 as usize].span))
            .collect();
        let mut done = Ok(());
        for (k, (ty, span)) in params.into_iter().enumerate() {
            let Some(field) = self.bool_field(self.program.funcs[func.0].vars[k].ty) else {
                continue;
            };
            let name = &self.program.funcs[func.0].name;
            let msg = format!(
                "`gpuCode` can't describe `{name}`, which takes a `{}`, whose field `{field}` is a `bool`",
                self.cx.display(ty)
            );
            self.cx.error(Diagnostic::error(msg, span).with_note(
                "a `bool` is a byte in Velt's memory and has no place in a uniform block there: make it a `u32`, with 0 and 1, or a parameter of its own",
            ));
            done = Err(Reported);
        }
        // What goes from corners to pixels, or into an image: `bool` itself is told by its name.
        let ret = self.program.funcs[func.0].ret;
        if let Some(field) = ret.and_then(|t| self.bool_field(t)) {
            let f = self.cx.fn_info(d);
            let (name, at) = (hir::declared_fn_name(&f.name).to_string(), f.name_span);
            let ty = self.cx.display(f.ret);
            let msg = format!("`gpuCode` can't describe `{name}`, which returns a `{ty}`, whose field `{field}` is a `bool`");
            self.cx.error(Diagnostic::error(msg, at).with_note(
                "no `bool` goes from corners to pixels or into an image there: make it a `u32`, with 0 and 1",
            ));
            done = Err(Reported);
        }
        done
    }

    /// Why the graphics card can't hold a value of type `t`, when its name doesn't tell.
    pub(super) fn type_note(&mut self, t: TyId) -> Option<String> {
        if let Some(fields) = self.struct_fields(t) {
            if fields.is_empty() {
                return Some("a struct without fields has no form there".into());
            }
            let (name, ty) = (fields.into_iter()).find(|(_, t)| self.plain_ty(*t).is_none())?;
            let what = self.type_text(ty);
            return Some(format!("its field `{name}` {what}"));
        }
        if self.cx.ty.nothing_of(t).is_some() {
            return Some(
                "nothing there is `null` or `undefined`: say so with a `bool` beside it".into(),
            );
        }
        if matches!(self.cx.ty.kind(t), TyKind::Tuple(_)) {
            return Some("write a `struct` for the numbers: a function can return one".into());
        }
        // Nobody would write std's `Map` as a struct.
        let object = match self.cx.ty.kind(t) {
            TyKind::Adt(d, _) => {
                let own = |a: &crate::defs::AdtInfo| {
                    !self.cx.modules.get(a.module).is_some_and(|m| m.is_std)
                };
                self.cx.adt(*d).is_some_and(own) && self.cx.enum_info(*d).is_none()
            }
            TyKind::Dyn(..) => self.cx.dynamic(t).is_none(),
            _ => false,
        };
        object.then(|| "a `struct` of numbers can be used there: its fields never change".into())
    }

    /// `{ x: 1, y: 2 }`, whose fields are in the struct's order.
    pub(super) fn make_struct(&mut self, fields: &[hir::Expr], e: &hir::Expr) -> R<Val> {
        let ty = match self.plain_ty(e.ty) {
            Some(ty) if ty.has_fields() => ty,
            _ => return Err(self.refuse_value(e)),
        };
        let vals = self.values(fields.iter())?;
        Ok(self.made_of(ty, vals))
    }

    /// `base.field`, by the field's place.
    pub(super) fn field(&mut self, base: &hir::Expr, index: u32, e: &hir::Expr) -> R<Val> {
        if !self.plain_ty(base.ty).is_some_and(Ty::has_fields) {
            let plain = self.plain_ty(e.ty);
            return match plain.and_then(|ty| self.value(e)?.to(ty)) {
                Some(l) => self.lit(l, e.span),
                None => Err(self.refuse_value(e)),
            };
        }
        let base = self.expr(base)?;
        Ok(self.field_of(base.e, base.ty, index))
    }

    fn field_of(&self, base: Expr, ty: Ty, index: u32) -> Val {
        let s = match ty {
            Ty::Struct(s) => s,
            Ty::Vec(_) | Ty::Ints(_) | Ty::Bools(_) => return self.part(base, index),
            Ty::Mat(n) => return super::vectors::column(base, n, index),
            _ => unreachable!("ICE: a field of a number"),
        };
        let ty = self.program.structs[s.0].fields[index as usize].1;
        let e = match base {
            // The language evaluates what is made of constants while it makes the program, and
            // refuses an overflow there, which the check of a constant expression has to see.
            Expr::Make(_, mut xs) if !xs.iter().any(Expr::has_call) => {
                xs.swap_remove(index as usize)
            }
            // One field of what lies in memory: not all of it for this.
            Expr::Load(of, form, base) => {
                let form = self.program.field_form(of, index as usize, ty, form);
                loaded(ty, form, Expr::Field(base, s, index))
            }
            base => Expr::Field(Box::new(base), s, index),
        };
        let known = match &e {
            Expr::Lit(l) => Some(*l),
            Expr::Const(c) => self.program.consts[c.0].values.first().copied(),
            Expr::Var(v) => self.f.known[v.0],
            _ => None,
        };
        Val { e, ty, known }
    }

    /// `const { x, y: { z } } = init`: a variable for each name.
    pub(super) fn declare_fields(&mut self, fields: &[(u32, hir::Pat)], init: &hir::Expr) -> R<()> {
        if !self.plain_ty(init.ty).is_some_and(Ty::has_fields) {
            return Err(self.refuse_value(init));
        }
        let mut whole = self.expr(init)?;
        if !matches!(&whole.e, Expr::Var(v) if !self.f.vars[v.0].mutable) {
            let at = self.f.out.len();
            self.keep(&mut whole, at);
        }
        self.take_fields(fields, whole)
    }

    /// Until they are declared, a use of a name in `pat` is no error of its own.
    pub(super) fn bad_names(&mut self, pat: &hir::Pat) {
        match &pat.kind {
            PatKind::Binding(l, _) => {
                self.f.slots.insert(*l, Slot::Bad);
            }
            PatKind::Adt { fields } => fields.iter().for_each(|(_, p)| self.bad_names(p)),
            PatKind::Tuple(pats) => pats.iter().for_each(|p| self.bad_names(p)),
            PatKind::Array { elems, rest } => {
                elems.iter().for_each(|p| self.bad_names(p));
                if let Some(l) = rest {
                    self.f.slots.insert(*l, Slot::Bad);
                }
            }
            _ => {}
        }
    }

    fn take_fields(&mut self, fields: &[(u32, hir::Pat)], whole: Val) -> R<()> {
        for (index, p) in fields {
            let part = self.field_of(whole.e.clone(), whole.ty, *index);
            match &p.kind {
                PatKind::Binding(l, _) => {
                    let local = self.f.locals[l.0 as usize].clone();
                    let var = self.var(&local.name, part.ty, local.mutable, part.known);
                    self.emit(StmtKind::Let(var, Some(part.e)));
                    self.f.slots.insert(*l, Slot::Var(var));
                }
                PatKind::Adt { fields } if part.ty.has_fields() => {
                    self.take_fields(fields, part)?;
                }
                PatKind::Wildcard => {}
                _ => return Err(self.refuse("takes a value apart", p.span)),
            }
        }
        Ok(())
    }

    /// The module's constant `d`, a struct, read at `span`: it is written where it is read.
    pub(super) fn constant_struct(&mut self, d: DefId, span: Span) -> R<Val> {
        let Some(DefInfo::Global(g)) = self.cx.info.get(d.0 as usize) else {
            return Err(Reported);
        };
        let (name, mutable, init) = (g.name.clone(), g.mutable, g.init.clone());
        if mutable {
            let does = format!("reads `{name}`, a `let` of its module");
            return Err(self.refuse(&does, span));
        }
        let made = init.ok_or(Reported)?;
        match self.written_out(&made, 0)? {
            Some(v) => Ok(v),
            None => Err(self.not_written_out(&name, span)),
        }
    }

    /// `e`, a struct or a field of one, of literals and constants; `None` for anything else.
    pub(super) fn written_out(&mut self, e: &hir::Expr, depth: u32) -> R<Option<Val>> {
        // Constants may be made of each other.
        if depth > 16 {
            return Ok(None);
        }
        let Some(ty) = self.plain_ty(e.ty) else {
            return Ok(None);
        };
        if !ty.has_fields() {
            if let H::Local(l, _) = &e.kind {
                return Ok(self.written.get(l).cloned());
            }
            let value = self.value(e).and_then(|v| v.to(ty));
            return value.map(|l: Lit| self.lit(l, e.span)).transpose();
        }
        match &e.kind {
            H::AdtLit {
                fields,
                spread: None,
                ..
            } => {
                let mut made = vec![];
                for f in fields {
                    match self.written_out(f, depth + 1)? {
                        Some(v) => made.push(v),
                        None => return Ok(None),
                    }
                }
                Ok(Some(self.made_of(ty, made)))
            }
            H::Global(d) => match self.cx.info.get(d.0 as usize) {
                Some(DefInfo::Global(g)) if !g.mutable => match g.init.clone() {
                    Some(init) => self.written_out(&init, depth + 1),
                    None => Ok(None),
                },
                _ => Ok(None),
            },
            // Fields in another order than the struct's, worked out in the one they are written in.
            H::Block(b) => {
                for s in &b.stmts {
                    let hir::StmtKind::Let {
                        local,
                        init: Some(init),
                    } = &s.kind
                    else {
                        return Ok(None);
                    };
                    match self.written_out(init, depth + 1)? {
                        Some(v) => self.written.insert(*local, v),
                        None => return Ok(None),
                    };
                }
                match &b.value {
                    Some(v) => self.written_out(v, depth + 1),
                    None => Ok(None),
                }
            }
            H::Local(l, _) => Ok(self.written.get(l).cloned()),
            H::Upcast(x) => self.written_out(x, depth + 1),
            // `vec3f(0, -9.8, 0)`.
            H::Call {
                callee: Callee::Def(d, _),
                args,
            } if self.makes_vector(*d) => {
                let mut made = vec![];
                for a in args {
                    match self.written_out(a, depth + 1)? {
                        Some(v) => made.push(v),
                        None => return Ok(None),
                    }
                }
                self.vector_of(*d, made, e.span).transpose()
            }
            H::Call {
                callee: Callee::Intrinsic(Intrinsic::Share | Intrinsic::Clone),
                args,
            } if args.len() == 1 => self.written_out(&args[0], depth + 1),
            _ => Ok(None),
        }
    }
}
