//! The type table in a unit.

use super::{Codec, Reader, Writer};
use crate::hir::{TyId, TyKind, TyTable};
use crate::types::Types;

/// The type table as its kinds in order: decoding interns them again, which gives each its id
/// back (a damaged table that does not is refused) and rebuilds the intern map.
impl Codec for Types {
    fn enc(&self, w: &mut Writer) {
        let Types {
            table,
            unit,
            never,
            error,
            bool_,
            str_,
            i32,
            i64,
            u64,
            usize,
            f64,
            bigint_named,
            inferred_fns,
            // The inverse of `readonly_elems`: built again when decoding.
            readonly_arrays: _,
            readonly_elems,
            array_rests,
            // From `array_rests` and `readonly_elems`: built again when decoding.
            array_rest_ids: _,
            // The inverse of `void_plains`: built again when decoding.
            void_unions: _,
            void_plains,
            // The inverse of `any_fallbacks`: built again when decoding.
            any_twins: _,
            // Only the program's code makes one, never std's.
            overload_anys: _,
            any_fallbacks,
        } = self;
        // Before the table: a read-only array is a twin of `T[]` (`TyTable::twin`), and a
        // `T | void` one of `T | undefined`, which interning its kind again would not give back.
        readonly_elems.enc(w);
        array_rests.enc(w);
        void_plains.enc(w);
        any_fallbacks.enc(w);
        w.uint(table.len() as u64);
        for i in 0..table.len() as u32 {
            table.kind(TyId(i)).enc(w);
        }
        for t in [unit, never, error, bool_, str_, i32, i64, u64, usize, f64] {
            t.enc(w);
        }
        bigint_named.enc(w);
        inferred_fns.enc(w);
    }

    fn dec(r: &mut Reader) -> Self {
        let readonly_elems: rustc_hash::FxHashMap<TyId, TyId> = Codec::dec(r);
        let array_rests: rustc_hash::FxHashMap<TyId, crate::array_rest::ArrayRest> = Codec::dec(r);
        let readonly_arrays = (readonly_elems.iter())
            .filter(|(a, _)| !array_rests.contains_key(a))
            .map(|(&a, &e)| (e, a))
            .collect();
        let array_rest_ids = (array_rests.iter())
            .filter_map(|(t, parts)| Some(((*readonly_elems.get(t)?, parts.clone()), *t)))
            .collect();
        let void_plains: rustc_hash::FxHashMap<TyId, TyId> = Codec::dec(r);
        let void_unions = void_plains.iter().map(|(&v, &p)| (p, v)).collect();
        let any_fallbacks: rustc_hash::FxHashMap<TyId, (TyId, TyId)> = Codec::dec(r);
        let any_twins = any_fallbacks.iter().map(|(&t, &(_, f))| (f, t)).collect();
        let n = r.len();
        let mut table = TyTable::new();
        for i in 0..n as u32 {
            let k = Codec::dec(r);
            // Interning an option looks at the type it is of, which comes before it in the table.
            let past = matches!(&k, TyKind::Option(of, _) if of.0 >= i);
            if r.failed || past {
                r.fail();
                break;
            }
            let twin = readonly_elems.contains_key(&TyId(i))
                || void_plains.contains_key(&TyId(i))
                || any_fallbacks.contains_key(&TyId(i));
            let id = match twin {
                true => table.twin(k),
                false => table.intern(k),
            };
            if id != TyId(i) {
                r.fail();
                break;
            }
        }
        let mut ids = [TyId(0); 10];
        for t in &mut ids {
            *t = TyId::dec(r);
        }
        let [unit, never, error, bool_, str_, i32, i64, u64, usize, f64] = ids;
        Types {
            table,
            unit,
            never,
            error,
            bool_,
            str_,
            i32,
            i64,
            u64,
            usize,
            f64,
            bigint_named: Codec::dec(r),
            inferred_fns: Codec::dec(r),
            readonly_arrays,
            readonly_elems,
            array_rests,
            array_rest_ids,
            void_unions,
            void_plains,
            any_twins,
            any_fallbacks,
            overload_anys: Default::default(),
        }
    }
}
