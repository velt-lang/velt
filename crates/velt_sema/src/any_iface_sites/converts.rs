//! What one function says of what this module's questions go by, for a reload that asks whether an edit
//! changes it (`crate::view_refusal::kept`).

use std::collections::hash_map::DefaultHasher;
use std::hash::Hash;

use super::scan::{Scan, Scanner};
use crate::ctx::Ctx;
use crate::hir::{Def, TyId};

/// Told apart by a number, for a [`Conversions::each`], and by the types it mentions, in order.
type Say<'s> = &'s mut dyn FnMut(&[TyId], &dyn Fn(&mut DefaultHasher));

pub(crate) struct Conversions(Scanner);

impl Conversions {
    pub(crate) fn of(cx: &Ctx) -> Conversions {
        Conversions(Scanner::of(cx))
    }

    /// Calls `say` with each thing the body of `d` says, wherever in it. The first number of each is below 20.
    pub(crate) fn each(&self, cx: &Ctx, d: &Def, say: Say) {
        let Some(scan) = self.0.def(&cx.ty, d) else {
            return;
        };
        let Scan {
            convs,
            casts,
            held,
            sites,
            bounds,
            defines,
            written,
            iface_calls,
            virtuals,
            thrown,
        } = &scan;
        for (t, _) in convs {
            say(&[*t], &|s| 0u8.hash(s));
        }
        for (from, to, _) in casts {
            say(&[*from, *to], &|s| 1u8.hash(s));
        }
        for t in held {
            say(&[*t], &|s| 2u8.hash(s));
        }
        for (made, (def, targs, _)) in sites {
            say(targs, &|s| (3u8, made, def, targs.len()).hash(s));
        }
        for (t, iface, slot, _) in bounds {
            say(&[*t], &|s| (4u8, iface, slot).hash(s));
        }
        for (t, value, _) in defines {
            let types: Vec<TyId> = value.iter().chain([t]).copied().collect();
            say(&types, &|s| (5u8, value.is_some()).hash(s));
        }
        for key in written {
            say(&[], &|s| (6u8, key).hash(s));
        }
        for (iface, slot, args, own, _) in iface_calls {
            let types = [&args[..], &own[..]].concat();
            say(&types, &|s| (7u8, iface, slot, args.len()).hash(s));
        }
        for (t, slot) in virtuals {
            say(&[*t], &|s| (8u8, slot).hash(s));
        }
        if *thrown {
            say(&[], &|s| 9u8.hash(s));
        }
    }
}
