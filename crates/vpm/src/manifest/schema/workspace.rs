//! The fields of `velt.workspace.velt`.

use super::{Entry, Field, Kind};

/// The workspace object of `velt.workspace.velt`: `export const workspace: Workspace = { … }`
/// ([`crate::workspace`]).
pub const WORKSPACE: &[Field] = &[
    Field {
        key: "members",
        kind: Kind::StrArray { values: &[] },
        ty: "string[]",
        required: true,
        doc: "The member packages: `/`-separated globs relative to the workspace root \
              (`\"packages/*\"`, `\"apps/**\"`), each matching directories that hold a \
              `package.velt`; a `!` prefix excludes (`\"!packages/old\"`), and `\".\"` is \
              the root's own package.",
    },
    Field {
        key: "version",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "The version of every member whose `package.velt` says `version: \"workspace\"`. \
              A member with a version of its own keeps it.",
    },
    Field {
        key: "velt",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "The velt versions that build every member, as a package's `velt` field. Members \
              of a workspace leave it out.",
    },
    Field {
        key: "registry",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "The registry of every member, as a package's `registry` field. Members of a \
              workspace leave it out.",
    },
    Field {
        key: "registries",
        kind: Kind::Map(Entry::Str),
        ty: "Record<string, string>",
        required: false,
        doc: "The registry of every package under a root, as a package's `registries` field. \
              Members of a workspace leave it out.",
    },
    Field {
        key: "dependencies",
        kind: Kind::Map(Entry::Dependency),
        ty: "Record<string, Dependency>",
        required: false,
        doc: "Requirements the members share: a member's `name: \"workspace\"` uses the one \
              written here.",
    },
];
