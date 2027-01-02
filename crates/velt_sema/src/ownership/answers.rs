//! What others can read of the modes inferred for a function, for a reload that asks whether that is another
//! now (`super::again`).

use std::hash::Hasher;

use rustc_hash::{FxHashMap, FxHashSet, FxHasher};

use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnInfo};
use crate::hir::{Body, Def, DefId, FnDef, LocalId, PassMode};
use crate::units::codec::content_of;

/// The parameters a function borrows and shares into what it keeps, itself or through one it calls
/// (`infer::kept_by_share`): what its caller reads of its body, which no mode says.
pub(super) type Shared = FxHashSet<(DefId, usize)>;

/// [`Shared`] of all of `fns`.
pub(super) fn shared_params(cx: &Ctx, fns: &[DefId]) -> Shared {
    let mut from: FxHashMap<(DefId, usize), Vec<(DefId, usize)>> = FxHashMap::default();
    let mut work = vec![];
    for &d in fns {
        super::infer::param_shares(cx, d, &mut |k, to| match to {
            None => work.push((d, k)),
            Some(to) => from.entry(to).or_default().push((d, k)),
        });
    }
    let mut out = Shared::default();
    while let Some(p) = work.pop() {
        if out.insert(p) {
            work.extend(from.get(&p).into_iter().flatten());
        }
    }
    out
}

/// Notes in `shared`, which is right for every function they call, what the functions `of` share.
pub(super) fn share_again(cx: &Ctx, of: &[DefId], shared: &mut Shared) {
    shared.retain(|(d, _)| !of.contains(d));
    let mut on = vec![];
    for &d in of {
        super::infer::param_shares(cx, d, &mut |k, to| match to {
            None => _ = shared.insert((d, k)),
            Some(to) => on.push(((d, k), to)),
        });
    }
    // One of them may call itself.
    while let Some(at) = on.iter().position(|(_, to)| shared.contains(to)) {
        shared.insert(on.swap_remove(at).0);
    }
}

/// What others can read of the answers for the functions `of`, as one number. Every field of both
/// records is named here, so that a new one is decided on.
/// `by_name`: whatever the order is in which a closure captured its variables, which is its maker's and its own business.
pub(super) fn answers(cx: &Ctx, of: &[DefId], shared: &Shared, by_name: bool) -> u64 {
    let mut h = FxHasher::default();
    let modes = |h: &mut FxHasher, m: PassMode| h.write_u8(m as u8);
    for &d in of {
        let (DefInfo::Fn(info), Some(Def::Fn(f))) =
            (&cx.info[d.0 as usize], &cx.defs[d.0 as usize])
        else {
            continue;
        };
        #[rustfmt::skip]
        let FnInfo {
            this, params, fixed_modes, escaping, keeps_fn_params, soft_params, modified_params,
            modified_captures, written_params, written_captures, known_params, known_captures,
            lent_fn_params,
            // Its declaration's, or its check's, which a reload has compared already
            // (`kept_reload::signature`).
            name: _, name_span: _, span: _, module: _, kind: _, generics: _, ret: _, ret_span: _,
            ret_source: _, source: _, state: _, throw_srcs: _, declared_throws: _, owner: _,
            is_async: _, host: _, c: _, intrinsic: _, unsafe_intrinsic: _, rest: _, sig_unsafe: _,
            generator: _, extern_sig: _, is_generator: _, is_async_gen: _, is_private: _,
            is_getter: _, inline_marker: _, variants: _, inherits_this: _, ret_this: _,
            assigns_capture: _,
            // Read for its own body alone.
            local_kinds: _, soft_moves: _, mutated_captures: _, mutated_through: _, body_facts: _,
            // Later rules'.
            throws: _,
        } = &**info;
        h.write_u32(d.0);
        this.iter().for_each(|t| modes(&mut h, t.mode));
        params.iter().for_each(|p| modes(&mut h, p.mode));
        for b in [*fixed_modes, *escaping, *keeps_fn_params] {
            h.write_u8(u8::from(b));
        }
        soft_params.iter().for_each(|k| h.write_usize(*k));
        h.write_u8(0xff);
        for w in [
            *modified_params,
            *written_params,
            *known_params,
            *lent_fn_params,
        ] {
            h.write_u64(w);
        }
        #[rustfmt::skip]
        let FnDef {
            params, captures, body: Body { locals, block: _ }, shares_captures,
            name: _, generics: _, ret: _, is_async: _, is_generator: _, self_ty: _, span: _,
            // Later rules'.
            let_go: _, throws: _,
        } = f;
        let name = |l: LocalId| content_of(&locals[l.0 as usize].name);
        let mut order: Vec<usize> = (0..captures.len()).collect();
        if by_name {
            order.sort_by_key(|&i| name(captures[i].inner));
        }
        let bit = |w: u64, i: usize| u8::from(i >= 64 || w >> i & 1 != 0);
        for &i in &order {
            let c = &captures[i];
            modes(&mut h, c.mode);
            h.write_u8(u8::from(locals[c.inner.0 as usize].mutable));
            for w in [*modified_captures, *written_captures, *known_captures] {
                h.write_u8(bit(w, i));
            }
        }
        let order: Vec<usize> = (order.into_iter())
            .chain(captures.len()..params.len())
            .collect();
        for &k in &order {
            let p = &params[k];
            modes(&mut h, p.mode);
            h.write_u8(u8::from(locals[p.local.0 as usize].mutable));
        }
        h.write_u8(u8::from(*shares_captures));
        for (at, _) in (order.iter().enumerate()).filter(|(_, k)| shared.contains(&(d, **k))) {
            h.write_usize(at);
        }
        h.write_u8(0xff);
        let mut forced: Vec<u64> = (cx.kept_fns.forced.iter())
            .filter(|(of, _)| *of == d)
            .map(|(_, l)| match by_name {
                true => name(*l),
                false => u64::from(l.0),
            })
            .collect();
        forced.sort_unstable();
        forced.into_iter().for_each(|l| h.write_u64(l));
    }
    h.finish()
}
