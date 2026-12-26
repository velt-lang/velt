//! A kept function's symbol and signature, as bytes.

use super::names::{get_bytes, get_text, put_bytes};
use crate::vir::{Function, Inline, Linkage, LocalDecl, ParamAttrs, Ty};

/// The scalar types a signature has (`Ty::Agg` is never in one).
const TYPES: [Ty; 14] = [
    Ty::I8,
    Ty::I16,
    Ty::I32,
    Ty::I64,
    Ty::U8,
    Ty::U16,
    Ty::U32,
    Ty::U64,
    Ty::F32,
    Ty::F64,
    Ty::Bool,
    Ty::Ptr,
    Ty::V128,
    Ty::Unit,
];

/// `f`'s symbol and signature, as [`read_head`] reads them; `None`: it is of a kind that is
/// lowered in every build (called from C, or for CPUs with an extension).
pub(super) fn write_head(f: &Function) -> Option<Vec<u8>> {
    if f.c_abi.is_some() || f.target != crate::simd::ExtSet::NONE || f.linkage == Linkage::Import {
        return None;
    }
    let ty = |t: &Ty| TYPES.iter().position(|x| x == t).map(|at| at as u8);
    let mut out = vec![];
    put_bytes(f.symbol.as_bytes(), &mut out);
    let flags = [
        f.linkage == Linkage::Export,
        f.is_poll,
        f.cold,
        f.rare,
        f.stops_unwind,
        f.inline == Inline::Always,
        f.inline == Inline::Never,
        !f.param_attrs.is_empty(),
    ];
    let bits = flags.iter().enumerate();
    out.push(bits.fold(0, |all, (i, on)| all | u8::from(*on) << i));
    out.push(ty(&f.ret)?);
    let mut params = vec![];
    for (i, p) in f.params.iter().enumerate() {
        params.push(ty(p)?);
        let name = f.locals.get(i).and_then(|l| l.name.as_deref());
        put_bytes(name.unwrap_or("").as_bytes(), &mut params);
        if let Some(a) = f.param_attrs.get(i) {
            let flags = [a.noalias, a.readonly, a.frozen, a.nonnull];
            let bits = flags.iter().enumerate();
            params.push(bits.fold(0, |all, (i, on)| all | u8::from(*on) << i));
            params.extend(a.dereferenceable.to_le_bytes());
        }
    }
    put_bytes(&params, &mut out);
    Some(out)
}

/// What a caller's code in a debug build goes by of the signature `head`: not the names of the
/// parameters, nor what is known of the objects passed (`Function::param_attrs`), which the function's
/// own code alone uses.
pub fn head_for_callers(head: &[u8]) -> Option<Vec<u8>> {
    let mut f = read_head(head)?;
    f.param_attrs.clear();
    f.locals.clear();
    write_head(&f)
}

/// The function of [`write_head`], without a block.
pub(super) fn read_head(mut from: &[u8]) -> Option<Function> {
    let mut f = Function::new(
        get_text(&mut from)?.to_string(),
        vec![],
        Ty::Unit,
        Linkage::Internal,
    );
    let (&flags, rest) = from.split_first()?;
    let (&ret, mut rest) = rest.split_first()?;
    let has = |i: u8| flags & (1 << i) != 0;
    if has(0) {
        f.linkage = Linkage::Export;
    }
    (f.is_poll, f.cold, f.rare, f.stops_unwind) = (has(1), has(2), has(3), has(4));
    f.inline = match (has(5), has(6)) {
        (true, _) => Inline::Always,
        (_, true) => Inline::Never,
        _ => Inline::Default,
    };
    f.ret = *TYPES.get(usize::from(ret))?;
    let mut params = get_bytes(&mut rest)?;
    while let Some((&ty, after)) = params.split_first() {
        params = after;
        let ty = *TYPES.get(usize::from(ty))?;
        let name = get_text(&mut params)?;
        let name = (!name.is_empty()).then(|| name.to_string());
        f.params.push(ty);
        f.locals.push(LocalDecl::new(ty, name));
        if has(7) {
            let (&bits, after) = params.split_first()?;
            let (bytes, after) = after.split_first_chunk()?;
            params = after;
            let has = |i: u8| bits & (1 << i) != 0;
            f.param_attrs.push(ParamAttrs {
                noalias: has(0),
                readonly: has(1),
                frozen: has(2),
                nonnull: has(3),
                dereferenceable: u64::from_le_bytes(*bytes),
            });
        }
    }
    Some(f)
}
