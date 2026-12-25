//! Where a module holds `Array.prototype` as a value (`(Array.prototype as any)[method]`), which
//! libraries do to wrap an array method and call it with an explicit `this`.

use crate::ast::{BinaryOp, Expr, ExprKind, Ident, Lit, Module};
use crate::visit::{self, Visit};

/// What a module may read from `Array.prototype` ([`array_prototype_reads`]).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ArrayPrototypeReads {
    /// The names read from a cast of it (`(Array.prototype as any)["push"]`).
    pub names: Vec<String>,
    /// It is held otherwise (`const proto: any = Array.prototype`): any name may be read.
    pub any: bool,
}

impl ArrayPrototypeReads {
    /// Does the module read nothing from it?
    pub fn is_empty(&self) -> bool {
        self.names.is_empty() && !self.any
    }
}

/// What `module` may read from `Array.prototype` held as a value. A member of it as written
/// (`Array.prototype.push.call(xs, 1)`) and a comparison with it hold none.
pub fn array_prototype_reads(module: &Module) -> ArrayPrototypeReads {
    let mut find = Find::default();
    visit::walk_module(module, &mut find);
    ArrayPrototypeReads {
        names: find.names,
        any: find.all > find.known,
    }
}

#[derive(Default)]
struct Find {
    names: Vec<String>,
    /// How often the module names it, and how many of those are no value or read by `names`.
    all: usize,
    known: usize,
}

impl Find {
    /// `object` read as its member `name`, `None` where the key isn't written.
    fn read(&mut self, object: &Expr, name: Option<&str>) {
        if is_it(object) {
            self.known += 1;
        } else if let (true, Some(name)) = (is_cast_of_it(object), name) {
            self.known += 1;
            self.names.push(name.to_string());
        }
    }
}

impl<'a> Visit<'a> for Find {
    fn expr(&mut self, e: &'a Expr) {
        match &e.kind {
            ExprKind::Member { object, prop, .. } => {
                self.all += usize::from(is_member(object, prop));
                self.read(object, Some(&prop.name));
            }
            ExprKind::Index { object, index, .. } if !is_it(object) => {
                let name = match &index.kind {
                    ExprKind::Lit(Lit::Str(s)) => Some(s.as_str()),
                    _ => None,
                };
                self.read(object, name);
            }
            ExprKind::Binary { op, lhs, rhs }
                if matches!(op.loose(), BinaryOp::Eq | BinaryOp::NotEq) =>
            {
                self.known += usize::from(is_it(lhs)) + usize::from(is_it(rhs));
            }
            _ => {}
        }
    }
}

fn is_member(object: &Expr, prop: &Ident) -> bool {
    prop.name == "prototype" && matches!(&object.kind, ExprKind::Ident(id) if id.name == "Array")
}

/// Is `e` `Array.prototype`?
fn is_it(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Paren(inner) => is_it(inner),
        ExprKind::Member { object, prop, .. } => is_member(object, prop),
        _ => false,
    }
}

/// Is `e` `Array.prototype` cast (`Array.prototype as unknown as Record<string, unknown>`)?
fn is_cast_of_it(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Paren(inner) => is_cast_of_it(inner),
        ExprKind::Cast { expr, .. } => is_it(expr) || is_cast_of_it(expr),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reads(src: &str) -> (Vec<String>, bool) {
        let (module, _) = crate::parse_file(velt_common::FileId(0), src);
        let r = array_prototype_reads(&module);
        (r.names, r.any)
    }

    #[test]
    fn the_names_read_from_a_cast() {
        let named = |names: &[&str]| (names.iter().map(|n| n.to_string()).collect(), false);
        assert_eq!(
            reads("const p = (Array.prototype as any).push;"),
            named(&["push"])
        );
        let record = "const p = (Array.prototype as unknown as Record<string, unknown>)[\"map\"];";
        assert_eq!(reads(record), named(&["map"]));
        assert_eq!(reads("Array.prototype.push.call(xs, 1);"), named(&[]));
        assert_eq!(
            reads("const b = Object.getPrototypeOf(x) === Array.prototype;"),
            named(&[])
        );
    }

    #[test]
    fn any_name_where_it_is_held() {
        assert_eq!(reads("const p: any = Array.prototype;"), (vec![], true));
        assert_eq!(
            reads("const f = (Array.prototype as any)[k];"),
            (vec![], true)
        );
        assert_eq!(reads("const f = Array.prototype[k];"), (vec![], true));
    }
}
