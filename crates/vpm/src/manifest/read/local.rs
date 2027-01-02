//! What is wrong in a `package.local.velt`, for the editor.

use super::*;
use crate::manifest::LOCAL_FILE;

const LOCAL_SHAPE: Shape = Shape {
    file: LOCAL_FILE,
    binding: "local",
    type_name: "LocalPackage",
    message: "the local file must be one `export const local: LocalPackage = { … }`",
};

/// What is wrong with the text of a `package.local.velt`, for the editor: the package manager reads the
/// file itself (packages/registry-core/src/manifest/local_file.velt). `above`: it is in a folder above
/// the packages, where it has `dependencies` alone.
pub fn local_problems(file: FileId, src: &str, above: bool) -> Diagnostics {
    let read = |r: &mut Reader, value: &Value| {
        let ValueKind::Object(fields) = &value.kind else {
            r.error(
                format!("`local` must be an object, not {}", value.kind.describe()),
                value.span,
            );
            return;
        };
        let mut part = vec![];
        for (key, v) in fields {
            let name = key.name.as_str();
            if schema::NOT_LOCAL.contains(&name) {
                r.error(
                    format!(
                        "`{name}` is package.velt's to say: a {} can't change it",
                        LOCAL_FILE
                    ),
                    key.span,
                );
            } else if above && name != "dependencies" {
                r.error(
                    format!(
                        "`{name}` in a {} above a package: there it may have `dependencies` alone; put `{name}` into one beside package.velt",
                        LOCAL_FILE
                    ),
                    key.span,
                );
            } else if name == schema::NATIVE_FROM_SOURCE.key {
                let names = matches!(&v.kind, ValueKind::Array(all) if all.iter().all(|e| matches!(e.kind, ValueKind::Str(_))));
                if !names && !matches!(v.kind, ValueKind::Bool(true)) {
                    r.error(
                        format!("`{name}` must be `true` or a list of packages' names"),
                        v.span,
                    );
                }
            } else {
                part.push((key, v));
            }
        }
        r.fields(&part);
    };
    match read_data(file, src, &LOCAL_SHAPE, read) {
        Ok(_) => vec![],
        Err(diags) => diags,
    }
}
