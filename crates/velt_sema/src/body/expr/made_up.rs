//! The names only a program the compiler makes up has (veltc `driver/package_program.rs`): `r0$plain` is
//! the function `plain` that calls of the function `r0` take when its `@variant` says so. No import can
//! name one, as its module needn't export it. The program is made to have it compiled, and never runs.

use std::sync::atomic::{AtomicBool, Ordering};

use velt_common::Span;

use crate::body::FnCx;
use crate::ctx::Item;
use crate::hir::DefId;

static MADE_UP: AtomicBool = AtomicBool::new(false);

/// The program this process checks is one the compiler made up.
pub fn program_is_made_up() {
    MADE_UP.store(true, Ordering::SeqCst);
}

impl FnCx<'_, '_> {
    /// The variant a made-up program names `name`; `None` in any other program, and in the modules it
    /// imports.
    pub(in crate::body) fn made_up_variant(&mut self, name: &str) -> Option<DefId> {
        // Its own code alone: what it imports is as in any program.
        if !MADE_UP.load(Ordering::Relaxed) || self.module != self.cx.root {
            return None;
        }
        let (function, plain) = name.split_once('$')?;
        let Item::Def(d) = self.cx.lookup_item_at(self.module, function, Span::DUMMY)? else {
            return None;
        };
        let variants = &self.cx.try_fn(d)?.variants;
        let mut plains = variants.iter().map(|v| v.plain);
        // A function's name has its module's in front.
        let is = |f: &str| f.rsplit("::").next() == Some(plain);
        plains.find(|&p| self.cx.try_fn(p).is_some_and(|f| is(&f.name)))
    }
}
