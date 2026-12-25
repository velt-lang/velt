//! The names of the flags beside fields a constructor may find unassigned (velt_sema
//! `collect/set_flags.rs` adds them, velt_vir sets and reads them).

use velt_syntax::ast;

/// The name of the field that tells whether field `f` is assigned: no program can write it, and
/// everything that lists an object's fields leaves private names out.
pub fn flag_name(f: &str) -> String {
    format!("{}{f} is set", ast::PRIVATE_NAME_PREFIX)
}

/// Is `name` one of [`flag_name`]?
pub fn is_flag(name: &str) -> bool {
    name.starts_with(ast::PRIVATE_NAME_PREFIX) && name.ends_with(" is set")
}
