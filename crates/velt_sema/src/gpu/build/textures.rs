//! The textures and samplers of velt/gpu. Each is a variable of the module there, as an array is, so
//! a helper that takes one is printed for each it is called with. The bodies std has for the
//! processor aren't read here.

use velt_common::{std_item, Diagnostic, Span};

use super::own::Texel;
use super::{Builder, Frame, Reported, Slot, Val, R};
use crate::defs::DefInfo;
use crate::gpu::ir::{Array, Buffer, Expr, FuncId, Handle, Lit, StmtKind, TextureOp, Ty, VarId};
use crate::gpu::level;
use crate::hir::{self, Callee, DefId, ExprKind as H, Intrinsic};

impl Builder<'_, '_> {
    /// A call of `d`, a method that reads a texture; `None` for any other function.
    pub(super) fn texture_call(&mut self, d: DefId, args: &[hir::Expr]) -> Option<R<Val>> {
        let Some(DefInfo::Fn(f)) = self.cx.info.get(d.0 as usize) else {
            return None;
        };
        // The method, and the type it is of.
        let (of, method) = f.name.rsplit_once('.')?;
        let op = match (of, method) {
            (
                std_item!(gpu_writable_texture_2d, "WritableTexture2D")
                | std_item!(gpu_writable_texture_2d_array, "WritableTexture2DArray"),
                _,
            ) => match method {
                "size" => TextureOp::Size,
                "layers" => TextureOp::Layers,
                _ => return None,
            },
            (
                std_item!(gpu_texture_2d, "Texture2D")
                | std_item!(gpu_texture_2d_array, "Texture2DArray")
                | std_item!(gpu_texture_cube, "TextureCube"),
                _,
            ) => match method {
                "sample" => TextureOp::Sample,
                "sampleLevel" => TextureOp::SampleLevel,
                "load" => TextureOp::Load,
                "size" => TextureOp::Size,
                "layers" => TextureOp::Layers,
                _ => return None,
            },
            (
                std_item!(gpu_depth_texture_2d, "DepthTexture2D")
                | std_item!(gpu_depth_texture_2d_array, "DepthTexture2DArray")
                | std_item!(
                    gpu_depth_texture_multisampled_2d,
                    "DepthTextureMultisampled2D"
                ),
                _,
            ) => match method {
                "compare" => TextureOp::Compare,
                "load" => TextureOp::LoadDepth,
                "size" => TextureOp::Size,
                "layers" => TextureOp::Layers,
                "samples" => TextureOp::Samples,
                _ => return None,
            },
            _ => return None,
        };
        let (texture, rest) = args.split_first()?;
        let (sampler, rest) = match op {
            TextureOp::Sample | TextureOp::SampleLevel | TextureOp::Compare => {
                (rest.first(), rest.get(1..)?)
            }
            _ => (None, rest),
        };
        Some(self.read_texture(op, texture, sampler, rest))
    }

    /// `texture.store(at, color)`, or `store(at, layer, color)`; `None` for a call of any other function than that.
    pub(super) fn store_texel(
        &mut self,
        d: DefId,
        args: &[hir::Expr],
        span: Span,
    ) -> Option<R<()>> {
        let info = self.cx.try_fn(d)?;
        let layered = match info.name.as_str() {
            std_item!(gpu_writable_texture_2d, "WritableTexture2D.store") => false,
            std_item!(
                gpu_writable_texture_2d_array,
                "WritableTexture2DArray.store"
            ) => true,
            _ => return None,
        };
        let [texture, rest @ ..] = args else {
            return None;
        };
        Some(self.named(texture).and_then(|texture| {
            let mut vals = self.values(rest.iter())?.into_iter();
            let mut next = || vals.next().map(|v| v.e).ok_or(Reported);
            let at = next()?;
            let layer = layered.then(&mut next).transpose()?;
            let color = next()?;
            self.f.writes = true;
            let texel = Texel {
                texture,
                at: self.spot(&at),
                layer: layer.as_ref().map(|l| self.line(l)),
                span,
            };
            self.f.touched.texels.push(texel);
            self.emit(StmtKind::StoreTexel(texture, at, layer, color));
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
        let mut xs: Vec<Expr> = vals.into_iter().map(|v| v.e).collect();
        // A pixel of one sample has levels instead, of which a texture of depths is read at the first.
        let handle = self.program.handles.get(&texture);
        if op == TextureOp::LoadDepth && handle != Some(&Handle::DepthSamples2d) {
            xs.push(Expr::Lit(Lit::I32(0)));
        }
        let e = Expr::Texture(op, texture, sampler, xs);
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

    /// Checks where the marked function `root`, called `func`, and those it calls read a texture
    /// without a level ([`level`]); `runs` says why it is none for pixels.
    pub(super) fn pixel_only(
        &mut self,
        root: Frame,
        func: FuncId,
        runs: Option<&str>,
        discards: bool,
    ) -> R<Option<Vec<VarId>>> {
        let f = &self.program.funcs[func.0];
        let may_be_same = |v: VarId| {
            matches!(
                f.vars[v.0].ty,
                Ty::Struct(_) | Ty::Bool | Ty::F32 | Ty::I32 | Ty::U32
            )
        };
        let Some(found) = level::pixel_only(&self.program, func, may_be_same) else {
            return Ok(None);
        };
        let (read, msg, note) = match (runs, found.wrong) {
            (Some(why), _) => (
                found.first,
                format!("this reads a texture with `sample`, {why}: this can't run on the graphics card"),
                "the graphics card takes the level from the pixels beside the one it colours, which only a function for pixels has: write `sampleLevel` with a level",
            ),
            (None, Some(read)) => (
                read,
                "this reads a texture with `sample` under a condition that may differ between two pixels: this can't run on the graphics card".into(),
                "the graphics card takes the level from four pixels beside each other, which all have to come here: read the texture before the condition, or write `sampleLevel` with a level; a condition of constants and of the structs, numbers and `bool`s the marked function takes is the same for every pixel",
            ),
            (None, None) => return Ok(Some(found.uniform)),
        };
        // At the marked function's own line: what it calls may be right for another.
        let at = read.way.first().copied().unwrap_or(Span::DUMMY);
        let mut d = Diagnostic::error(msg, at).with_note(note);
        if discards && runs.is_none() {
            d = d.with_note("a pixel it returned `null` for has to go on to the read, but goes through no loop: read the texture before the `return null`, or before the loop");
        }
        if let Some(inner) = read.way.last().filter(|s| **s != at) {
            d = d.with_label(*inner, "read here");
        }
        self.frames.push(root);
        self.tell(d);
        self.frames.pop();
        Err(Reported)
    }

    /// The parameter of the marked function that `e`, a texture or a sampler, is.
    fn named(&mut self, e: &hir::Expr) -> R<Buffer> {
        if !self.is_parameter(e) && !self.uses_bad(e) {
            return Err(self.no_parameter(e.span));
        }
        match self.array(e)? {
            Array::Buffer(b) => Ok(b),
            Array::Const(_) | Array::Local(_) => Err(Reported),
        }
    }
}
