//! `for (const k in o)` of an `any` in a program where a class has static fields of a base class
//! (`class B extends A {}`, `A.c`): the class held visits those too, after its own, as JavaScript
//! does through the class's prototype, which `Object.keys` lists none of (#7414). The keys are then
//! std's `classForInKeys(o)`. In any other program the loop goes over `Object.keys(o)`, as the parser
//! writes it.

use velt_syntax::ast;

use super::loop_source::for_in_object;
use super::FnCx;
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    /// The keys of the loop over `iter`, the parser's `Object.keys(o)`, where they are std's
    /// (module docs); `None` for any other loop.
    pub(super) fn for_in_class_keys(&mut self, iter: &ast::Expr) -> Option<ast::Expr> {
        let object = for_in_object(iter)?;
        if !self.inherits_static_fields() {
            return None;
        }
        let t = self.trial_type(object)?;
        (self.cx.dynamic(t) == Some(crate::any::Dynamic::Any)).then(|| {
            // Loaded with the first such class used as a value, which may come later.
            (self.cx).demand_std(velt_common::std_module!(lang_hooks_class_statics));
            hooks::class_for_in_keys(ty::Any::of(object.clone())).ast(iter.span)
        })
    }
}
