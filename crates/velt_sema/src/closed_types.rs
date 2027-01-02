//! Written types that say the same in every round of the check (`crate::rounds`), for the errors no
//! round takes away (`crate::settled_errors`). A type that is written may still say something else in
//! another round: `typeof x` is what `x` was inferred to be, and a class's field without a type has its
//! initializer in the type's place. So a type counts only where it is spelled of named classes,
//! interfaces, enums and built-in types, of unions, arrays, tuples and objects of such, and of
//! aliases that are. Anything else may change.

use rustc_hash::FxHashMap;

use velt_common::{FileId, Span};
use velt_syntax::ast::{self, TypeExprKind as K};
use velt_syntax::visit;

use crate::ctx::{Ctx, Item};
use crate::defs::DefInfo;
use crate::hir::TyId;
use crate::types::is_built_in_type_name;

/// The types written in the modules asked about, by where. Read only once there is an error.
#[derive(Clone, Default)]
pub(crate) struct WrittenAt<'m> {
    modules: FxHashMap<FileId, FxHashMap<Span, &'m ast::TypeExpr>>,
}

struct Types<'m>(FxHashMap<Span, &'m ast::TypeExpr>);

impl<'m> visit::Visit<'m> for Types<'m> {
    fn ty(&mut self, t: &'m ast::TypeExpr) {
        self.0.insert(t.span, t);
    }
}

/// How deep aliases are followed: one that names itself isn't closed.
const DEEPEST: usize = 16;

impl<'m> Ctx<'m> {
    /// Does the type written at `at` say the same in every round?
    pub(crate) fn is_closed_at(&mut self, at: Span) -> bool {
        let Some(module) = self.modules.iter().position(|m| m.file == at.file) else {
            return false;
        };
        // Std is checked before the program, by itself.
        if self.scopes[module].is_std {
            return true;
        }
        let ast = &self.modules[module].ast;
        let types = (self.settled_errors.types.modules.entry(at.file)).or_insert_with(|| {
            let mut types = Types(FxHashMap::default());
            visit::walk_module(ast, &mut types);
            types.0
        });
        let Some(&t) = types.get(&at) else {
            return false;
        };
        self.is_closed(t, module, &[], 0)
    }

    /// Is `t`, an object type with a name, written as an alias of a closed type?
    pub(crate) fn is_closed_alias(&self, t: TyId) -> bool {
        let Some((module, name, _)) = self.gen.binding.alias_homes.get(&t) else {
            return false;
        };
        match self.scopes[*module].items.get(name) {
            Some(Item::Alias(a)) => self.is_closed_decl(*a, &[], 0),
            _ => false,
        }
    }

    fn is_closed_decl(&self, alias: u32, args: &[ast::TypeExpr], depth: usize) -> bool {
        let a = &self.aliases[alias as usize];
        let params: Vec<&str> = (a.decl.generics.iter())
            .map(|g| g.name.name.as_str())
            .collect();
        depth < DEEPEST
            && a.outer.is_empty()
            && params.len() == args.len()
            && self.is_closed(&a.decl.ty, a.module, &params, depth + 1)
    }

    /// `is_closed_at` of `t`, written in `module`, where `bound` are type parameters.
    fn is_closed(&self, t: &ast::TypeExpr, module: usize, bound: &[&str], depth: usize) -> bool {
        let closed = |t: &ast::TypeExpr| self.is_closed(t, module, bound, depth);
        let fields = |fs: &[ast::ObjectTypeField]| fs.iter().all(|f| closed(&f.ty));
        match &t.kind {
            K::Named { path, args } => {
                if !args.iter().all(closed) {
                    return false;
                }
                if let [name] = &path[..] {
                    if args.is_empty() && bound.contains(&name.name.as_str()) {
                        return true;
                    }
                }
                match self.lookup_type_path_at(module, path, t.span) {
                    Some(Item::Alias(a)) => self.is_closed_decl(a, args, depth),
                    Some(Item::Def(d)) => {
                        let generics = match self.info.get(d.0 as usize) {
                            Some(DefInfo::Adt(a)) => a.generics.names.len(),
                            Some(DefInfo::Iface(i)) => i.generics.names.len(),
                            Some(DefInfo::Enum(_)) => 0,
                            _ => return false,
                        };
                        // None written of a generic one: inferred (`new Map()`).
                        generics == 0 || !args.is_empty()
                    }
                    None => matches!(&path[..], [name] if match args.is_empty() {
                        true => is_built_in_type_name(&name.name),
                        false => is_container(&name.name),
                    }),
                }
            }
            K::Array(t) | K::TupleRest(t) | K::TupleOptional(t) => closed(t),
            K::Tuple { elems: ts, .. } | K::Union(ts) | K::Intersection(ts) => {
                ts.iter().all(closed)
            }
            K::Function {
                params,
                ret,
                throws,
                ..
            } => params.iter().all(closed) && closed(ret) && throws.as_deref().is_none_or(closed),
            K::Object(fs) => fields(fs),
            K::IndexSig {
                fields: fs,
                key,
                value,
                ..
            } => fields(fs) && closed(&key.ty) && closed(value),
            K::Literal(_) | K::Null | K::Undefined | K::Void => true,
            _ => false,
        }
    }
}

/// A type of the check's own that holds what its arguments say (`Ctx::resolve_builtin`), and is no
/// question about them (`ReturnType`).
fn is_container(name: &str) -> bool {
    matches!(
        name,
        "Array" | "ReadonlyArray" | "ReadonlyMap" | "Promise" | "shared" | "Shared"
    )
}
