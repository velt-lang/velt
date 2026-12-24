//! The keys an object literal may not write: `__proto__` (the prototype in JavaScript) and,
//! in an object type, the names Velt keeps for private names and symbol keys.

use velt_syntax::ast;

use crate::body::FnCx;

impl FnCx<'_, '_> {
    /// Reports a `__proto__: v` entry of an object literal, which in JavaScript sets the prototype
    /// rather than a property (also in a `Record`); true if there is one.
    pub(in crate::body) fn proto_key(&mut self, props: &[ast::ObjectProp]) -> bool {
        let mut found = false;
        for p in props {
            if let ast::ObjectProp::KeyValue(k, _) = p {
                if k.name == "__proto__" {
                    self.cx.err(crate::reserved_key_message(&k.name), k.span);
                    found = true;
                }
            }
        }
        found
    }

    /// Reports the keys of an object literal that builds an object type (not a `Record`) whose
    /// names Velt uses for private names and symbol keys (`"#x"`, `"[Symbol.foo]"`); true if any.
    pub(super) fn reserved_keys(&mut self, props: &[ast::ObjectProp]) -> bool {
        let mut found = false;
        for p in props {
            let (ast::ObjectProp::KeyValue(k, _) | ast::ObjectProp::Shorthand(k)) = p else {
                continue;
            };
            // A callable object's hidden function (`expr::callables`) or an overload set's
            // signature, never written.
            if crate::symbols::is_computed_key(k) || crate::typeof_generic::compiler_key(k) {
                continue;
            }
            if k.name == "__proto__" && matches!(p, ast::ObjectProp::KeyValue(..)) {
                self.cx.err(crate::reserved_key_message(&k.name), k.span);
                found = true;
            } else if crate::reserved_key(&k.name) && k.name != "__proto__" {
                self.cx.err(
                    format!(
                        "the property name {:?} is not supported in an object type: Velt uses names starting with {} for private names and symbol keys (a `Record<string, V>` may hold it)",
                        k.name,
                        crate::reserved_prefixes(&k.name)
                    ),
                    k.span,
                );
                found = true;
            }
        }
        found
    }
}
