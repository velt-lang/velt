//! What a field's initializer reads more than once. It is checked outside any body, so no pass over
//! bodies (`crate::ownership`, `crate::moves`) finds that a temporary of it is used again after a
//! move: here each move that another read follows becomes a share of the value.
//!
//! ```ts
//! class Queue {
//!   last: Promise<unknown> = Promise.resolve(); // `<promise>`: converted, and what it stands for
//! }
//! ```
//!
//! What it reads of the program (a module's variable, another field) is shared where it is lowered.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{Expr, ExprKind as E, LocalId, UseMode};
use crate::ownership::make_share;
use crate::visit;

/// Has every move out of a temporary of `init` that is read again after it share its value (module
/// docs). A temporary left holding its value is dropped at the end of its block.
pub(super) fn share_again(cx: &mut Ctx, init: &mut Expr) {
    let read = |e: &Expr| match e.kind {
        E::Local(l, mode) if mode != UseMode::BorrowMut => Some((l, mode)),
        _ => None,
    };
    let mut left: FxHashMap<LocalId, usize> = FxHashMap::default();
    visit::exprs_in(init, &mut |e| {
        if let Some((l, _)) = read(e) {
            *left.entry(l).or_default() += 1;
        }
    });
    left.retain(|_, n| *n > 1);
    if left.is_empty() {
        return;
    }
    visit::exprs_in(init, &mut |e| {
        let Some((l, mode)) = read(e) else { return };
        let Some(n) = left.get_mut(&l) else { return };
        // (What a share borrows is met again as its argument.)
        *n = n.saturating_sub(1);
        if *n > 0 && mode == UseMode::Move && cx.is_shared_value(e.ty) {
            *n += 1;
            make_share(e);
        }
    });
}
