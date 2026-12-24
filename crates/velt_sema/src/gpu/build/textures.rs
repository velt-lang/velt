//! The textures and samplers of velt/gpu. Each is a variable of the module there, as an array is, so
//! a helper that takes one is printed for each it is called with. The bodies std has for the
//! processor aren't read here.

use velt_common::{std_item, Span};

use super::{Builder, Reported, Slot, Val, R};
use crate::defs::DefInfo;
use crate::gpu::ir::{Array, Buffer, Expr, StmtKind, TextureOp};
use crate::hir::{self, Callee, DefId, ExprKind as H, Intrinsic};

impl Builder<'_, '_> {
    /// A call of `d`, a method that reads a texture; `None` for any other function.
    pub(super) fn texture_call(&mut self, d: DefId, args: &[hir::Expr]) -> Option<R<Val>> {
        let Some(DefInfo::Fn(f)) = self.cx.info.get(d.0 as usize) else {
            return None;
        };
        let op = match f.name.as_str() {
            std_item!(gpu_writable_texture_2d, "WritableTexture2D.size") => TextureOp::Size,
            std_item!(gpu_texture_2d, "Texture2D.sampleLevel") => TextureOp::SampleLevel,
            std_item!(gpu_texture_2d, "Texture2D.load") => TextureOp::Load,
            std_item!(gpu_texture_2d, "Texture2D.size") => TextureOp::Size,
            _ => return None,
        };
        let (texture, rest) = args.split_first()?;
        let (sampler, rest) = match op {
            TextureOp::SampleLevel => (rest.first(), rest.get(1..)?),
            _ => (None, rest),
        };
        Some(self.read_texture(op, texture, sampler, rest))
    }

    /// `texture.store(at, color)`; `None` for a call of any other function than that.
    pub(super) fn store_texel(
        &mut self,
        d: DefId,
        args: &[hir::Expr],
        span: Span,
    ) -> Option<R<()>> {
        let info = self.cx.try_fn(d)?;
        if info.name != std_item!(gpu_writable_texture_2d, "WritableTexture2D.store") {
            return None;
        }
        let [texture, rest @ ..] = args else {
            return None;
        };
        Some(self.named(texture).and_then(|texture| {
            let [at, color] =
                <[Val; 2]>::try_from(self.values(rest.iter())?).map_err(|_| Reported)?;
            self.f.writes = true;
            let spot = self.spot(&at.e);
            self.f.touched.texels.push((texture, spot, span));
            self.emit(StmtKind::StoreTexel(texture, at.e, color.e));
            Ok(())
        }))
    }

    fn read_texture(
        &mut self,
        op: TextureOp,
        texture: &hir::Expr,
        sampler: Option<&hir::Expr>,
        rest: &[hir::Expr],
    ) -> R<Val> {
        let texture = self.named(texture)?;
        let sampler = sampler.map(|s| self.named(s)).transpose()?;
        let vals = self.values(rest.iter())?;
        let e = Expr::Texture(
            op,
            texture,
            sampler,
            vals.into_iter().map(|v| v.e).collect(),
        );
        let ty = self.expr_ty(&e);
        Ok(Val { e, ty, known: None })
    }

    /// Is `e`, a texture or a sampler, one by its own name?
    fn is_parameter(&self, e: &hir::Expr) -> bool {
        match &e.kind {
            H::Local(l, _) => matches!(self.f.slots.get(l), Some(Slot::Array(_))),
            H::Call {
                callee: Callee::Intrinsic(Intrinsic::Share | Intrinsic::Clone),
                args,
            } => args.len() == 1 && self.is_parameter(&args[0]),
            _ => false,
        }
    }

    pub(super) fn no_parameter(&mut self, span: Span) -> Reported {
        let does = "uses a texture or sampler that is no parameter";
        self.refuse_with(does, span, |d| {
            d.with_note("each is a variable the library declares there: take it as a parameter, and use it by that name")
        })
    }

    /// The parameter of the marked function that `e`, a texture or a sampler, is.
    fn named(&mut self, e: &hir::Expr) -> R<Buffer> {
        if !self.is_parameter(e) && !self.uses_bad(e) {
            return Err(self.no_parameter(e.span));
        }
        match self.array(e)? {
            Array::Buffer(b) => Ok(b),
            Array::Const(_) => Err(Reported),
        }
    }
}
