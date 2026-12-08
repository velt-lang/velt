//! **wasm32** (`wasm32-wasip1`, `wasm32-unknown-unknown`): clang's basic C ABI for WebAssembly
//! (`WebAssemblyABIInfo`, the default; not its experimental multivalue one):
//! - A struct of one scalar field (nested structs of one field too), as big as the struct,
//!   crosses as that scalar: an argument in its place, a result as the function's result.
//! - Any other struct is passed by value on the stack: the caller copies it into its own frame
//!   and passes the copy's address (`byval`), and a result comes back through a pointer the
//!   caller passes first (`sret`).
//!
//! WebAssembly has no argument registers to run out of, so nothing here depends on what came
//! before.

use super::{Arg, Pass, Plan, Ret, StructShape};
use crate::vir::Ty;

/// The scalar a struct of one field crosses as, if `s` is one.
fn single(s: &StructShape) -> Option<Ty> {
    match s.fields.as_slice() {
        &[(t, 0)] if t.scalar_size() == Some(s.size) => Some(t),
        _ => None,
    }
}

/// The wasm32 classification of a call with `args` returning `ret`.
pub(super) fn classify(args: &[Arg], ret: Option<&StructShape>) -> Plan {
    let ret = match ret {
        None => Ret::Value,
        Some(s) => match single(s) {
            Some(t) => Ret::Words(vec![t]),
            None => Ret::Sret {
                size: s.size,
                align: s.align,
            },
        },
    };
    let args = (args.iter())
        .map(|a| match a {
            Arg::Scalar(_) => Pass::Value,
            Arg::Struct(s) => match single(s) {
                Some(t) => Pass::Words(vec![t]),
                None => Pass::ByVal {
                    size: s.size,
                    align: s.align,
                },
            },
        })
        .collect();
    Plan { args, ret }
}
