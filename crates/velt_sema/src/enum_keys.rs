//! Enum members as member names (#923): `[ReactiveFlags.SKIP]?: boolean` in an interface, an
//! object type or a class, `{ [Flags.SKIP]: true }` and `o[Flags.SKIP]` name the member whose
//! name is the member's value, `"__v_skip"` for `SKIP = "__v_skip"`, or the number as `String`
//! spells it for a numeric enum (`[Kind.A]` is `"0"`), as in TypeScript. The value is read from
//! the enum's declaration, so a key resolves before the enum's members are collected.

#[path = "enum_objects.rs"]
pub(crate) mod objects;
pub(crate) use objects::after_initializers as rewrite;

use crate::collect::enum_values::{enum_values, is_string_enum};
use crate::collect::shapes::const_str;
use crate::ctx::{Ctx, Item};

impl Ctx<'_> {
    /// The member name `Enum.Member` written in `module` stands for, if `Enum` is an enum
    /// declared in the program and `Member` one of its members.
    pub(crate) fn enum_key(&self, module: usize, path: &str) -> Option<String> {
        let (enum_name, member) = path.split_once('.')?;
        let Some(Item::Def(d)) = self.lookup_item(module, enum_name) else {
            return None;
        };
        let decl = self.enum_info(d).filter(|e| !e.is_union)?.decl?;
        let at = decl.variants.iter().position(|v| v.name.name == member)?;
        let value = match is_string_enum(decl) {
            true => const_str(decl.variants[at].discriminant.as_ref()?)?,
            false => enum_values(decl)[at]?.to_string(),
        };
        (!crate::reserved_key(&value)).then_some(value)
    }
}
