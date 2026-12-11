//! The entry object of every native executable, for every target: `main` defined and global,
//! `velt_main` (the program object's) its one import, so the object names nothing of std's or of
//! the runtime's.

use object::{Object, ObjectSymbol};

use super::objects::{obj_name, TARGETS};
use crate::emit_entry_object;

#[test]
fn entry_object_for_every_target() {
    for (target, fmt, arch) in TARGETS {
        let bytes = emit_entry_object(target).unwrap_or_else(|e| panic!("{target}: {e}"));
        let file = object::File::parse(&*bytes).unwrap_or_else(|e| panic!("{target}: {e}"));
        assert_eq!(
            (file.format(), file.architecture()),
            (fmt, arch),
            "{target}"
        );
        let find = |name: &str| {
            file.symbols()
                .find(|s| s.name() == Ok(obj_name(fmt, name).as_str()))
                .unwrap_or_else(|| panic!("{target}: no `{name}`"))
        };
        let main = find("main");
        assert!(main.is_definition() && main.is_global(), "{target}: main");
        assert!(find("velt_main").is_undefined(), "{target}: velt_main");
        let imports: Vec<String> = (file.symbols())
            .filter(|s| s.is_undefined() && !s.name().unwrap_or("").is_empty())
            .map(|s| s.name().unwrap_or("").to_string())
            .collect();
        assert_eq!(imports, [obj_name(fmt, "velt_main")], "{target}");
    }
}
