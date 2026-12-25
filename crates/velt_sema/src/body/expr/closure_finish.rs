//! A checked closure made its `Def::Fn` (closure.rs, which says how one is encoded): its locals
//! numbered anew, captures first, and its params, the captures' and the declared ones.

use velt_common::Span;

use super::closure::Checked;
use crate::body::{FnCx, Frame};
use crate::defs::ParamSig;
use crate::hir::{self, Def, LocalId, PassMode, TyId};

/// New local order: captures, then declared params, then the rest.
fn local_order(frame: &Frame, captures: &[hir::Capture], declared: &[LocalId]) -> Vec<LocalId> {
    let mut order: Vec<LocalId> = captures.iter().map(|c| c.inner).collect();
    order.extend(declared.iter().copied());
    for i in 0..frame.locals.len() as u32 {
        if !order.contains(&LocalId(i)) {
            order.push(LocalId(i));
        }
    }
    order
}

impl FnCx<'_, '_> {
    pub(super) fn finish_closure(&mut self, c: Checked) {
        let Checked {
            def,
            frame,
            mut block,
            declared,
            ptys,
            ret,
            mut captures,
            is_async,
            generator,
            span,
        } = c;
        // A variable this closure modifies that the enclosing closure captured is modified by
        // that one too (#913): a handler or timer callback whose own closure assigns its capture
        // must stay on its task (`crate::ownership::local_async`).
        for c in &frame.captures {
            if let Some(at) = c.mutated_at {
                if let Some(p) = self.f.captures.iter_mut().find(|p| p.inner == c.outer) {
                    p.mutated_at.get_or_insert(at);
                }
            }
        }
        self.drop_unread_wholes(&frame.typed_cases, &mut block);
        let order = local_order(&frame, &captures, &declared);
        let mut map = vec![LocalId(0); order.len()];
        for (new, old) in order.iter().enumerate() {
            map[old.0 as usize] = LocalId(new as u32);
        }
        crate::visit::remap_locals(&mut block, &map);
        self.remap_nested_captures(&mut block, &map);
        let mut locals = vec![];
        let mut kinds = vec![];
        for old in &order {
            let mut l = frame.locals[old.0 as usize].clone();
            if let Some(c) = frame.captures.iter().find(|c| c.inner == *old) {
                l.mutable = c.mutated;
            }
            locals.push(l);
            kinds.push(frame.kinds[old.0 as usize]);
        }
        for c in &mut captures {
            c.inner = map[c.inner.0 as usize];
        }
        let mut params: Vec<hir::Param> = captures
            .iter()
            .map(|c| hir::Param {
                local: c.inner,
                ty: locals[c.inner.0 as usize].ty,
                mode: c.mode,
            })
            .collect();
        // A generator keeps its arguments until it is done: they are owned, like an async one's.
        let owned = is_async || generator.is_some();
        let sigs = self.declared_params(&frame, &declared, &ptys, &map, &mut params, owned, span);
        self.cx.note_any_off_in(def, &frame);
        let info = self.cx.fn_info_mut(def);
        info.params = sigs;
        info.ret = ret;
        info.is_async = is_async;
        info.is_generator = generator.is_some();
        info.is_async_gen = generator == Some(true);
        info.local_kinds = kinds;
        info.throw_srcs = frame.uncaught;
        info.soft_moves = frame.soft_moves;
        // The HIR `ret` of an async function is what its body returns (`T` of `Promise<T>`).
        let body_ret = if is_async {
            self.cx.ty.async_result(ret)
        } else {
            ret
        };
        let info = self.cx.fn_info(def);
        let mut fndef = hir::FnDef {
            name: info.name.clone(),
            generics: info.generics.len() as u32,
            params,
            ret: body_ret,
            is_async: is_async || generator == Some(true),
            is_generator: generator.is_some(),
            self_ty: None,
            captures,
            shares_captures: false,
            body: hir::Body { locals, block },
            throws: None,
            span,
        };
        // As the function's it is in, whose locals it captures.
        let body = self.body_def.map_or(span, |d| self.cx.fn_info(d).span);
        crate::body::hidden_names::settle(&mut fndef.body.locals, body);
        self.cx.defs[def.0 as usize] = Some(Def::Fn(fndef));
    }

    /// The declared params (after the capture params): non-Copy ones borrowed, or owned by an
    /// async closure (its code clones them into the future; see hir.rs "M3 additions").
    #[allow(clippy::too_many_arguments)] // the closure's frame, local renumbering and output
    fn declared_params(
        &mut self,
        frame: &Frame,
        declared: &[LocalId],
        ptys: &[TyId],
        map: &[LocalId],
        params: &mut Vec<hir::Param>,
        is_async: bool,
        span: Span,
    ) -> Vec<ParamSig> {
        let mut sigs = vec![];
        for (l, ty) in declared.iter().zip(ptys) {
            let mode = if self.cx.is_copy(*ty) {
                PassMode::Copy
            } else if is_async {
                PassMode::Owned
            } else {
                PassMode::Borrow
            };
            params.push(hir::Param {
                local: map[l.0 as usize],
                ty: *ty,
                mode,
            });
            sigs.push(ParamSig {
                name: frame.locals[l.0 as usize].name.clone(),
                span,
                ty: *ty,
                mode,
                default: None,
            });
        }
        sigs
    }
}
