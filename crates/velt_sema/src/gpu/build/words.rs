//! velt/gpu's functions that are a word of the graphics card's own language, beside `Math`'s: `mix`,
//! `inverseSqrt`, `unpack4x8unorm`. What std has for the processor isn't read here.

use velt_common::{std_module, Span};

use super::sign::Sign;
use super::{Builder, Reported, Val, R};
use crate::defs::DefInfo;
use crate::gpu::ir::{Builtin, Expr, Lit, Packed, Ty};
use crate::hir::{self, DefId};

fn packed(name: &str) -> Option<Packed> {
    Some(match name {
        "4x8unorm" => Packed::Unorm8,
        "4x8snorm" => Packed::Snorm8,
        "2x16unorm" => Packed::Unorm16,
        "2x16snorm" => Packed::Snorm16,
        "2x16float" => Packed::Float16,
        _ => return None,
    })
}

impl Builder<'_, '_> {
    /// A call of `d`: `None` when it is none of these.
    pub(super) fn card_word(&mut self, d: DefId, args: &[hir::Expr], span: Span) -> Option<R<Val>> {
        let Some(DefInfo::Fn(f)) = self.cx.info.get(d.0 as usize) else {
            return None;
        };
        let (module, name) = f.name.rsplit_once("::")?;
        let word = match (module, name) {
            (std_module!(gpu_fract), "fract") => Builtin::Fract,
            (std_module!(gpu_blend), "mix") => Builtin::Mix,
            (std_module!(gpu_blend), "clamp") => return Some(self.clamp(args, span)),
            (std_module!(gpu_blend), "smoothstep") => return Some(self.smoothstep(args, span)),
            (std_module!(gpu_pow), "pow") => return Some(self.own_pow(args, span)),
            (std_module!(gpu_numbers), "step") => Builtin::Step,
            (std_module!(gpu_numbers), "exp2") => Builtin::Exp2,
            (std_module!(gpu_numbers), "roundEven") => Builtin::RoundEven,
            (std_module!(gpu_numbers), "reverseBits") => Builtin::ReverseBits,
            (std_module!(gpu_numbers), "inverseSqrt") => {
                return Some(self.inverse_sqrt(args, span))
            }
            (std_module!(gpu_pack), name) => match name.strip_prefix("un") {
                Some(name) => Builtin::Unpack(packed(name.strip_prefix("pack")?)?),
                None => Builtin::Pack(packed(name.strip_prefix("pack")?)?),
            },
            _ => return None,
        };
        let vals = match self.values(args.iter()) {
            Ok(vals) => vals,
            Err(r) => return Some(Err(r)),
        };
        if vals.iter().all(|v| v.ty == Ty::F32) {
            return Some(self.builtin(word, vals, span));
        }
        let mut vals = vals;
        if let Builtin::Pack(Packed::Float16) | Builtin::Unpack(Packed::Float16) = word {
            // In an expression of constants one that is infinite, or too large for 16 bits, is refused.
            for v in vals.iter_mut().filter(|v| v.e.is_constant()) {
                let at = self.f.out.len();
                self.keep(v, at);
            }
        }
        let e = Expr::Builtin(word, vals.into_iter().map(|v| v.e).collect());
        let ty = self.expr_ty(&e);
        Some(Ok(Val { e, ty, known: None }))
    }

    /// `inverseSqrt(x)`, which is only for an `x` above 0.
    fn inverse_sqrt(&mut self, args: &[hir::Expr], span: Span) -> R<Val> {
        let vals = self.values(args.iter())?;
        let [x] = &vals[..] else {
            return Err(Reported);
        };
        if matches!(x.known, Some(Lit::F32(_))) && self.sign(&x.e) != Sign::Above {
            let does = "calls `inverseSqrt` with a number that isn't above 0";
            return Err(self.refuse_with(does, span, |d| d));
        }
        self.builtin(Builtin::InverseSqrt, vals, span)
    }
}
