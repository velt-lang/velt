//! The fields of `package.velt`, in one table: the reader's known keys, and what editors complete
//! and explain ([`super::ide`]). `std/package/` (manifest.velt, workspace.velt) declares the same fields as Velt types (a test
//! keeps them in line).

use super::NATIVE_TARGETS;

/// One field of an object in the manifest.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub key: &'static str,
    pub kind: Kind,
    /// Its type as `std/package/manifest.velt` writes it.
    pub ty: &'static str,
    /// Whether the field must be written.
    pub required: bool,
    pub doc: &'static str,
}

/// What a field holds.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Str,
    Bool,
    /// A whole number.
    Num,
    /// An array of strings; when `values` is not empty, each is one of them.
    StrArray {
        values: &'static [&'static str],
    },
    /// An array whose elements are strings or objects with these fields (`allowNative`).
    Entries(&'static [Field]),
    /// An object with these fields.
    Object(&'static [Field]),
    /// An object whose keys the user picks (package names, alias patterns).
    Map(Entry),
}

/// What a [`Kind::Map`] maps its keys to.
#[derive(Clone, Copy, Debug)]
pub enum Entry {
    /// A string (`paths` targets).
    Str,
    /// A semver requirement, or an object with [`DEPENDENCY`]'s fields.
    Dependency,
    /// A conditional import: a file, or an object of conditions to files (`crate::imports`).
    Import,
    /// A C library: an object with [`C_LIBRARY`]'s fields.
    CLibrary,
    /// A C library's additions for a build condition: an object with [`C_PLATFORM`]'s fields.
    CPlatform,
    /// A whole number (`nativeThreads` pool sizes).
    Num,
}

/// The fields a `package.local.velt` can't have: they say what the package is.
pub const NOT_LOCAL: &[&str] = &["name", "version", "velt", "registry", "registries"];

/// The one field that only a `package.local.velt` has.
pub const NATIVE_FROM_SOURCE: Field = Field {
    key: "nativeFromSource",
    kind: Kind::StrArray { values: &[] },
    ty: "true | string[]",
    required: false,
    doc: "The packages from a repository or an archive whose C and Rust sources may be built here, or \
          `true` for all: what `VELT_NATIVE_FROM_SOURCE=1` allows for one command. `allowNative` has \
          to name them all the same.",
};

/// The manifest object: `export const pkg: Package = { … }`.
pub const PACKAGE: &[Field] = &[
    Field {
        key: "name",
        kind: Kind::Str,
        ty: "string",
        required: true,
        doc: "The package name, which is also its import path: one or more segments joined by `/` \
              (`text-kit`, `acme/auth`), each lowercase letters, digits, `_` and `-`, starting \
              with a letter.",
    },
    Field {
        key: "version",
        kind: Kind::Str,
        ty: "string",
        required: true,
        doc: "A semantic version, such as `\"0.1.0\"`.",
    },
    Field {
        key: "velt",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "The velt versions that build the package, such as `\"0.1\"`: the newest \
              installed `0.1.x` (`\"0.1.3\"`: at least `0.1.3`; `\"=0.1.3\"`: exactly). The \
              velt launcher runs that toolchain, installing it when it is missing.",
    },
    Field {
        key: "description",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "One line about the package, shown by `velt search` and registry listings: at most \
              300 characters, no line breaks, no surrounding whitespace.",
    },
    Field {
        key: "keywords",
        kind: Kind::StrArray { values: &[] },
        ty: "string[]",
        required: false,
        doc: "Search words, such as `[\"json\", \"parser\"]`: at most 10, each lowercase \
              letters, digits and `-` (at most 32 characters).",
    },
    Field {
        key: "entry",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "The program's root file, a `/`-separated path inside the package \
              (default `\"src/main.velt\"`).",
    },
    Field {
        key: "private",
        kind: Kind::Bool,
        ty: "boolean",
        required: false,
        doc: "`true` for a package that must never be published: `velt publish` refuses it, \
              whichever registry it would go to.",
    },
    Field {
        key: "registry",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "The registry for dependencies and `velt publish`: an `http://` or `https://` URL \
              (default: https://registry.veltpm.com, or `VELT_REGISTRY`'s directory; `VELT_REGISTRY` \
              set to a URL takes precedence). Only the root \
              package's is used.",
    },
    Field {
        key: "registries",
        kind: Kind::Map(Entry::Str),
        ty: "Record<string, string>",
        required: false,
        doc: "The registry of every package under a root, by root: with `{ acme: \
              \"https://packages.acme.example\" }`, `acme` and `acme/…` come from there and from \
              nowhere else, whatever `registry` and `VELT_REGISTRY` say. Only the root package's \
              are used.",
    },
    Field {
        key: "dependencies",
        kind: Kind::Map(Entry::Dependency),
        ty: "Record<string, Dependency>",
        required: false,
        doc: "Dependencies by package name: a semver requirement (`\"^1.2\"`) or \
              `{ version?, path? }`.",
    },
    Field {
        key: "devDependencies",
        kind: Kind::Map(Entry::Dependency),
        ty: "Record<string, Dependency>",
        required: false,
        doc: "Dependencies of the package's own tests, benches and tools, written as in \
              `dependencies`. Whoever depends on the package doesn't get them, and what the \
              package exports (its modules under `src/` and its `entry`) can't import them. \
              `velt add --dev` adds one.",
    },
    Field {
        key: "paths",
        kind: Kind::Map(Entry::Str),
        ty: "Record<string, string>",
        required: false,
        doc: "Import aliases, like TypeScript's `compilerOptions.paths`: \
              `{ \"@app/*\": \"src/*\" }`. A pattern and its target have at most one `*`, at \
              the end; targets stay inside the package.",
    },
    Field {
        key: "imports",
        kind: Kind::Map(Entry::Import),
        ty: "Record<string, Import>",
        required: false,
        doc: "Conditional imports, like Node's `imports`: `#name` → a file, or the files per \
              build condition, `{ \"#io\": { js: \"./src/io/js.velt\", default: \
              \"./src/io/native.velt\" } }`. The first condition the build has wins; `default` \
              comes last. A `#name` resolves only in the package's own modules.",
    },
    Field {
        key: "hostModules",
        kind: Kind::Map(Entry::Str),
        ty: "Record<string, string>",
        required: false,
        doc: "The JavaScript of the host modules the package's `declare host(\"m\")` functions \
              import, for the glue a `velt build --host <package>` build writes: \
              `{ kv: \"./src/kv.mjs\" }`. Each file is an ES module below `./src/` whose default \
              export makes the module's functions. A package provides only modules it declares; \
              `velt:` modules are the runtime's.",
    },
    Field {
        key: "host",
        kind: Kind::Object(HOST),
        ty: "Host",
        required: false,
        doc: "Makes the package a host package: `velt build --host <package>` builds programs \
              for the JavaScript platform it describes, with no compiler change.",
    },
    Field {
        key: "jsx",
        kind: Kind::Object(JSX),
        ty: "Jsx",
        required: false,
        doc: "How the package's modules compile JSX.",
    },
    Field {
        key: "define",
        kind: Kind::Map(Entry::Str),
        ty: "Record<string, string>",
        required: false,
        doc: "Build-time constants, as Vite's `define`: `{ __DEV__: \"false\" }`. Each value is \
              the source of a literal (`true`, `false`, `null`, a number, or a quoted string \
              such as `\"\\\"1.0\\\"\"`); every use of the name as a value is that literal, so \
              `if (__DEV__)` branches fold. Only the root package's apply.",
    },
    Field {
        key: "native",
        kind: Kind::Object(NATIVE),
        ty: "Native",
        required: false,
        doc: "The package's native code: the C libraries its `declare c` functions name.",
    },
    Field {
        key: "allowNative",
        kind: Kind::Entries(ALLOW_NATIVE),
        ty: "AllowNative[]",
        required: false,
        doc: "The packages with native code (C libraries) the program allows: \
              `[\"sqlite\"]` from the registry (or a local path), \
              `{ name: \"llama\", git: \"https://…\" }` from that repository, \
              `{ name: \"duck\", url: \"https://…/releases/download/\" }` from archives under that \
              prefix. Installing or building with any other package that has native code, or \
              with a listed one from another source, is an error. Only the root package's \
              applies.",
    },
    Field {
        key: "nativeThreads",
        kind: Kind::Map(Entry::Num),
        ty: "Record<string, number>",
        required: false,
        doc: "The most threads each C library's pool runs its async calls on, by library name \
              (`{ llama: 2 }`), from 1 to 4096: over the packages' own `threads`, under \
              `VELT_NATIVE_THREADS_<LIB>` at run time. Only the root package's applies.",
    },
    Field {
        key: "tsCompat",
        kind: Kind::StrArray { values: &[] },
        ty: "string[]",
        required: false,
        doc: "Folders whose modules stay valid TypeScript too, such as \
              `[\"src/components\", \"src/models\"]`: `/`-separated paths relative to the \
              package root. `velt check --ts-compat` and the editor lint them.",
    },
    Field {
        key: "lint",
        kind: Kind::Object(LINT),
        ty: "Lint",
        required: false,
        doc: "How loud the lint rules are in the package's own modules: `{ perf: \"warn\" }`.",
    },
    Field {
        key: "build",
        kind: Kind::Object(BUILD),
        ty: "Build",
        required: false,
        doc: "How the package's program is built. Only the root package's applies.",
    },
    Field {
        key: "workers",
        kind: Kind::Object(WORKERS),
        ty: "Workers",
        required: false,
        doc: "Where the module state of the package's own modules lives once a value is installed \
              on the workers (`serve`, `installOnWorkers`): `{ process: [\"src/store.ts\"] }`. \
              Only the root package's applies.",
    },
];

/// `workers`.
pub const WORKERS: &[Field] = &[
    Field {
        key: "process",
        kind: Kind::StrArray { values: &[] },
        ty: "string[]",
        required: false,
        doc: "Modules whose state the whole process shares, as one Node process does: \
              `/`-separated file paths relative to the package root. Request handlers take \
              turns on it.",
    },
    Field {
        key: "perWorker",
        kind: Kind::StrArray { values: &[] },
        ty: "string[]",
        required: false,
        doc: "Modules whose state each worker keeps a copy of, such as a cache: `/`-separated \
              file paths relative to the package root. A change one worker makes is not seen by \
              the others.",
    },
    Field {
        key: "checked",
        kind: Kind::StrArray { values: &[] },
        ty: "string[]",
        required: false,
        doc: "Dependencies whose module state is checked as the package's own (code a team owns \
              in a monorepo), by name. Other dependencies keep a copy per worker.",
    },
];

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

/// The object form of a dependency.
pub const DEPENDENCY: &[Field] = &[
    Field {
        key: "version",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "A semver requirement.",
    },
    Field {
        key: "path",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "A local package directory, relative to this manifest; with `git` or `url`, the \
              package's directory in the repository or the archive.",
    },
    Field {
        key: "git",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "A git repository URL (`https://…`, `ssh://…`, `git@host:path`): the package \
              comes from it, at the commit `velt.lock.json` records.",
    },
    Field {
        key: "branch",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "With `git`: the branch to follow (default: the repository's default branch); \
              `velt update` moves to its newest commit.",
    },
    Field {
        key: "tag",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "With `git`: a tag.",
    },
    Field {
        key: "rev",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "With `git`: a full commit hash.",
    },
    Field {
        key: "url",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "A release archive (`.tar.gz` or `.zip`) at an `https` URL: the package comes from \
              it, pinned by `sha256`. Use a project's real release assets: a forge's generated \
              archive of a tag can change bytes; for source, use `git` with a commit.",
    },
    Field {
        key: "sha256",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "With `url`: the archive's SHA-256 in lowercase hex. Required; `velt add <url>` \
              writes it. Another archive at that URL is an error, not an update.",
    },
    Field {
        key: "strip",
        kind: Kind::Num,
        ty: "number",
        required: false,
        doc: "With `url`: how many leading directories to remove, each the only entry at its \
              level (a release's one top directory: `strip: 1`).",
    },
];

/// The object form of an `allowNative` entry (`crate::manifest::allow_native`).
pub const ALLOW_NATIVE: &[Field] = &[
    Field {
        key: "name",
        kind: Kind::Str,
        ty: "string",
        required: true,
        doc: "The package's name.",
    },
    Field {
        key: "git",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "The git repository it is allowed from, at any commit. Compared without a \
              trailing `/` or `.git`, the host in any case, a default port dropped, and \
              `user@host:/path` as `ssh://user@host/path`; a home-relative `user@host:path` is \
              `ssh://user@host/~/path`, so it matches only that spelling.",
    },
    Field {
        key: "url",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "An https URL prefix its archives are allowed from, with a path under the host: \
              `https://github.com/o/duck/releases/download/`. It matches whole path segments.",
    },
];

/// `host` (`crate::host`).
pub const HOST: &[Field] = &[
    Field {
        key: "target",
        kind: Kind::Str,
        ty: "string",
        required: true,
        doc: "The target triple the host's builds are for: `\"wasm32-unknown-unknown\"`.",
    },
    Field {
        key: "condition",
        kind: Kind::Str,
        ty: "string",
        required: true,
        doc: "The condition the host's builds have on top of the target's, which `imports` \
              variants of any package can name: lowercase letters, digits and `-`, not one of \
              the built-in conditions.",
    },
    Field {
        key: "entry",
        kind: Kind::Str,
        ty: "string",
        required: true,
        doc: "The platform's entry: a JavaScript module below `./src/` that every build copies \
              beside its files under its file name. It imports `./program.wasm`, \
              `./velt_serve.mjs` (the glue's core) and `./velt_modules.mjs` (the host modules).",
    },
    Field {
        key: "scaffold",
        kind: Kind::Map(Entry::Str),
        ty: "Record<string, string>",
        required: false,
        doc: "Configuration files a build writes when absent, so edits stay: path in the build's \
              directory → the package's file below `./src/`. `{{name}}` in one becomes the \
              program's name.",
    },
];

/// `jsx`.
pub const JSX: &[Field] = &[Field {
    key: "importSource",
    kind: Kind::Str,
    ty: "string",
    required: false,
    doc: "The module whose `jsx-runtime` compiles JSX: a dependency, `\"velt/jsx\"` (the \
          default), a `paths` alias, or `./dir` relative to the package root. A \
          `// @jsxImportSource` comment in a file wins.",
}];

/// `lint`.
pub const LINT: &[Field] = &[
    Field {
        key: "perf",
        kind: Kind::Str,
        ty: "LintLevel",
        required: false,
        doc: "The level of every `perf/…` rule: `\"hint\"` (the default: `velt check --perf` \
              and the editor show them), `\"warn\"`, `\"deny\"` (`velt check` fails) or \
              `\"off\"`.",
    },
    Field {
        key: "rules",
        kind: Kind::Map(Entry::Str),
        ty: "Record<string, LintLevel>",
        required: false,
        doc: "Levels of single rules by code, which win over `perf`: \
              `{ \"perf/number-double\": \"off\" }`.",
    },
];

/// `build`.
pub const BUILD: &[Field] = &[
    Field {
        key: "cpu",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "The CPU the program is built for, as `velt build --cpu`: `\"baseline\"`, \
              `\"x86-64-v2\"` (the default on x86-64), `\"x86-64-v3\"`, `\"x86-64-v4\"`, \
              `\"native\"` or an LLVM CPU name such as `\"znver4\"`. `--cpu` and `VELT_CPU` take \
              precedence; a CPU of another architecture does not apply to a build for this one.",
    },
    Field {
        key: "wasm",
        kind: Kind::Object(WASM),
        ty: "Wasm",
        required: false,
        doc: "How the program is built for WebAssembly: `{ threads: true }`.",
    },
];

/// `build.wasm`.
pub const WASM: &[Field] = &[Field {
    key: "threads",
    kind: Kind::Bool,
    ty: "bool",
    required: false,
    doc:
        "Runs the program's tasks on several threads in a browser, as `velt build --threads`. For \
          `wasm32-unknown-unknown`; other builds do not use it. The page needs the headers \
          `Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy: \
          require-corp`; without them the program runs on one thread. Only the root package's \
          applies; a browser build without threads names the dependencies that ask for them.",
}];

/// `native.prebuilt`.
pub const PREBUILT: &[Field] = &[Field {
    key: "url",
    kind: Kind::Str,
    ty: "string",
    required: true,
    doc:
        "The address of the library for one version and target, with `{version}` and `{triple}` in \
          it: a file `velt native build --archive` made. `https` only.",
}];

/// `native`.
pub const NATIVE: &[Field] = &[
    Field {
        key: "targets",
        kind: Kind::StrArray {
            values: NATIVE_TARGETS,
        },
        ty: "string[]",
        required: false,
        doc: "The targets `velt publish` publishes the libraries of the package's C `sources` \
              and Rust crates for.",
    },
    Field {
        key: "prebuilt",
        kind: Kind::Object(PREBUILT),
        ty: "Prebuilt",
        required: false,
        doc: "Where the package's release has the libraries for `targets`. `velt publish` puts \
              their checksums into the package, and an install downloads the one it needs.",
    },
    Field {
        key: "c",
        kind: Kind::Map(Entry::CLibrary),
        ty: "Record<string, CLibrary>",
        required: false,
        doc: "The C libraries the package's `declare c(\"<library>\")` functions name, by that \
              name: where each comes from on each target, and its headers. `\"c\"`, the \
              platform's C library, needs no `system` (`c: { c: { headers: \
              [\"<string.h>\"] } }`). A package with this object has native code, which \
              programs allow.",
    },
];

/// `native.c.<library>`.
pub const C_LIBRARY: &[Field] = &[
    Field {
        key: "system",
        kind: Kind::Map(Entry::Str),
        ty: "Record<string, string>",
        required: false,
        doc: "The platform's library, by build condition (`darwin`, `linux`, `win32`, `native`, \
              `default`): `{ linux: \"sqlite3\" }` links `-lsqlite3`, and \
              `\"framework:Accelerate\"` under `darwin` a macOS framework. The first condition \
              the build has applies; a target none applies to can't call the library's functions.",
    },
    Field {
        key: "headers",
        kind: Kind::StrArray { values: &[] },
        ty: "string[]",
        required: false,
        doc: "The C headers the library's declarations are checked against when the package \
              builds, once per target: a path in the package (`\"native/sqlite3.h\"`), or \
              `\"<string.h>\"` for a C library header. Other libraries' headers aren't there \
              to find (`\"<sqlite3.h>\"`): the package ships its copy. A library the package \
              declares functions of lists them or says `unchecked`. `velt native headers` (run \
              by `velt publish`) records the check in c-headers.json for those who install it. A git dependency's \
              headers are compared with it, and a registry package's under `native/` when it \
              builds `sources` (only then does its archive ship `native/`).",
    },
    Field {
        key: "unchecked",
        kind: Kind::Bool,
        ty: "boolean",
        required: false,
        doc: "The library has no headers (a binary-only SDK): its declarations go unchecked, \
              which `velt check` and `allowNative`'s error say.",
    },
    Field {
        key: "threads",
        kind: Kind::Num,
        ty: "number",
        required: false,
        doc: "The most threads the library's pool runs its async calls on (`declare c async`), \
              from 1 to 4096; unset, as many as the cores. The root's `nativeThreads` and \
              `VELT_NATIVE_THREADS_<LIB>` at run time override it.",
    },
    Field {
        key: "sources",
        kind: Kind::StrArray { values: &[] },
        ty: "string[]",
        required: false,
        doc: "The library's C files, in the package under `native/` (`\"native/sqlite3.c\"`): \
              `velt native build` compiles them for each target with the pinned zig, and those \
              who install the package get the result prebuilt. A library has one of `sources`, \
              `crate` and `system`.",
    },
    Field {
        key: "crate",
        kind: Kind::Str,
        ty: "string",
        required: false,
        doc: "The directory of a Rust crate under `native/` (`\"native/md\"`), with its \
              `Cargo.toml` and `Cargo.lock`: the library is the crate's `extern \"C\"` functions. \
              `velt native build` builds it with cargo for each target, and those who install the \
              package get the result prebuilt. Without `headers`, its declarations are checked \
              against a header written from the crate. A library has one of `sources`, `crate` \
              and `system`.",
    },
    Field {
        key: "defines",
        kind: Kind::Map(Entry::Str),
        ty: "Record<string, string>",
        required: false,
        doc: "What its `sources` and headers are compiled with: `{ SQLITE_THREADSAFE: \"2\" }` \
              is `-DSQLITE_THREADSAFE=2`.",
    },
    Field {
        key: "includes",
        kind: Kind::StrArray { values: &[] },
        ty: "string[]",
        required: false,
        doc: "Directories under `native/` its `sources` and headers find `#include <...>` files \
              in, after the package root (`[\"native/glfw/include\"]` is \
              `-Inative/glfw/include`): for bundled sources written for an include path.",
    },
    Field {
        key: "platforms",
        kind: Kind::Map(Entry::CPlatform),
        ty: "Record<string, CPlatform>",
        required: false,
        doc: "What targets with a build condition (`darwin`, `linux`, `win32`, `native`, \
              `default`) compile and link besides `sources`, `defines` and `includes`: \
              `{ darwin: { sources: [\"native/cocoa.m\"], links: [\"framework:Cocoa\"] } }`. \
              Every condition the build has applies, in the order written. Only for a library \
              with `sources`.",
    },
];

/// `native.c.<library>.platforms.<condition>`.
pub const C_PLATFORM: &[Field] = &[
    Field {
        key: "sources",
        kind: Kind::StrArray { values: &[] },
        ty: "string[]",
        required: false,
        doc: "More C files under `native/` the condition's targets compile, after the \
              library's; Objective-C `.m` files only under `darwin`.",
    },
    Field {
        key: "defines",
        kind: Kind::Map(Entry::Str),
        ty: "Record<string, string>",
        required: false,
        doc: "More definitions its sources and headers are compiled with on those targets, \
              after the library's: `{ _GLFW_X11: \"1\" }`.",
    },
    Field {
        key: "includes",
        kind: Kind::StrArray { values: &[] },
        ty: "string[]",
        required: false,
        doc: "More directories under `native/` its sources and headers find includes in on \
              those targets, after the library's.",
    },
    Field {
        key: "links",
        kind: Kind::StrArray { values: &[] },
        ty: "string[]",
        required: false,
        doc: "The system libraries the library needs on those targets, which programs using it \
              link: `[\"gdi32\"]`, or `[\"framework:Cocoa\"]` under `darwin`.",
    },
];

/// The field `key` of `fields`.
pub fn field(fields: &'static [Field], key: &str) -> Option<&'static Field> {
    fields.iter().find(|f| f.key == key)
}

/// The fields of the object at `path` (keys from the manifest object down; a dependency's name
/// stands for itself), or `None` when its keys are the user's (`dependencies`, `paths`) or it is
/// not an object.
pub fn object_at(path: &[String]) -> Option<&'static [Field]> {
    let mut fields = PACKAGE;
    let mut rest = path;
    while let Some((key, tail)) = rest.split_first() {
        match field(fields, key)?.kind {
            Kind::Object(inner) => fields = inner,
            Kind::Entries(inner) => {
                // `allowNative.*` is an entry's object form.
                let (element, tail) = tail.split_first()?;
                if element != "*" || !tail.is_empty() {
                    return None;
                }
                return Some(inner);
            }
            Kind::Map(Entry::Dependency) => {
                // `dependencies.<name>` (and `devDependencies.<name>`) is a dependency object.
                let (_, tail) = tail.split_first()?;
                if !tail.is_empty() {
                    return None;
                }
                return Some(DEPENDENCY);
            }
            Kind::Map(Entry::CLibrary) => {
                // `native.c.<library>` is a C library object, with objects of its own.
                let (_, tail) = tail.split_first()?;
                fields = C_LIBRARY;
                rest = tail;
                continue;
            }
            Kind::Map(Entry::CPlatform) => {
                // `platforms.<condition>` is a platform object.
                let (_, tail) = tail.split_first()?;
                if !tail.is_empty() {
                    return None;
                }
                return Some(C_PLATFORM);
            }
            _ => return None,
        }
        rest = tail;
    }
    Some(fields)
}

/// The field at `path` (its last key), when the schema names it.
pub fn field_at(path: &[String]) -> Option<&'static Field> {
    let (key, parent) = path.split_last()?;
    field(object_at(parent)?, key)
}
