# package.velt — CONTRACT

The package manifest is `package.velt` at the package root, written in Velt and read without
compiling or running anything (design: [package-manifest.md](../design/package-manifest.md)).

```ts ignore
import type { Package } from "velt/package";

export const pkg: Package = {
  name: "hello",                // or "acme/hello": segments of [a-z0-9]+ words joined by - or _ ("Package names")
  version: "0.1.0",             // semver, required
  velt: "0.1",                  // optional: the toolchain versions that build it
  description: "Says hello",    // optional: one line, shown by `velt search`
  keywords: ["greeting"],       // optional: search words
  entry: "src/main.velt",       // optional: the default, inside the package
  private: true,                // optional: `velt publish` refuses the package
  registry: "https://registry.example.com",  // optional: the root package's registry
  registries: { acme: "https://packages.acme.example" },  // optional: a root's own registry
  dependencies: {
    json: "1.2",                // registry package, semver requirement
    http: { version: "0.3" },   // object form
    util: { path: "../util" },  // local package (version optional)
  },
  devDependencies: {            // optional: what only its own tests and tools import
    testkit: "0.4",
  },
  paths: {                      // optional import aliases
    "@app/*": "src/*",          // "@app/util" → src/util.velt or src/util/index.velt
    "@config": "src/config",    // exact alias
  },
  native: {                     // optional: the C libraries of `declare c` functions
    c: { tiny: { sources: ["native/tiny.c"], headers: ["native/tiny.h"] } },
    targets: ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin"],  // `sources` published prebuilt
    prebuilt: { url: "https://example.com/v{version}/hello-{triple}.bundle" }, // optional: in the release
  },
  tsCompat: ["src/models"],     // optional: folders kept TypeScript-compatible
  lint: { perf: "warn" },       // optional: how loud the lint rules are
  build: { cpu: "x86-64-v3", wasm: { threads: true } },  // optional: how the root package's program is built
  jsx: { importSource: "velt/jsx" },  // optional: the JSX runtime
  tools: { pack: "src/tools/pack.velt" },  // optional: programs for its users' command line
  define: { __DEV__: "false" }, // optional: build-time constants (for its own modules; the root package's for all)
  allowNative: ["velt/db/sqlite"],      // optional: packages whose native code the program allows
  nativeThreads: { tiny: 2 },   // optional: C libraries' pool sizes (root package only)
  workers: {                    // optional: where its modules' state lives on workers
    process: ["src/store.ts"],
    perWorker: ["src/cache.velt"],
    checked: ["json"],
  },
  imports: {                    // optional conditional imports
    "#io": { js: "./src/io/js.velt", default: "./src/io/native.velt" },
  },
  hostModules: { kv: "./src/kv.mjs" },  // optional: JS of `declare host("kv")`
  host: {                       // optional: a host package's platform
    target: "wasm32-unknown-unknown",
    condition: "edge",
    entry: "./src/entry.mjs",
    scaffold: { "edge.toml": "./src/edge.toml" },
  },
};
```

`velt/package` (`std/package/manifest.velt` and `workspace.velt`, re-exported by its `index.velt`)
declares the `Package` type (documentation, and the import resolves). The reader below is the
definition of a valid manifest; its fields are one table, `vpm::manifest::schema`, which a test
(`crates/vpm/src/manifest/tests.rs`) checks against `std/package/manifest.velt` and
`workspace.velt`. The package manager and the registry read it with
`packages/registry-core/src/manifest`, which `packages/velt-cli/tests/readers` holds to the same
answers: a key added to the table needs a case there. The language server does not analyze a file
named `package.velt` as a program: its diagnostics are the reader's, and completion and hover come
from the schema (`vpm::manifest::ide`). With the package's registry (`$VELT_REGISTRY` when it is a
URL, else `registry`, else `$VELT_REGISTRY`'s directory, else the public registry, as `velt install`
picks it) it also completes versions and package names, explains dependencies and checks
requirements against the versions that are not yanked plus the one `velt.lock.json` pins
(`vpm::manifest::ide::registry`, `crates/velt_lsp/src/registry.rs`). The data is fetched in the
background (at most four fetches at once, each within 5 s to connect and 15 s in all, kept five
minutes); completion waits up to 400 ms for data on its way, and an unreachable registry adds
nothing. A `registry` that is plain `http://` to another machine is not asked from the editor
(opening a checkout must not make it talk to hosts the checkout names); `$VELT_REGISTRY` is always
asked. A package under a root in `registries` is asked of that registry, by the same rule, and of no
other.

## The data-only subset (`vpm::manifest::read`)
- At most one import, `import type { … } from "velt/package"` naming at least one type; then
  exactly one `export const pkg: Package = <value>;`, and nothing else.
- Values are string literals, number literals, `true`/`false`, array literals and object literals
  whose keys are identifiers or string literals. Everything else (`null`, template literals,
  names, calls, `new`, operators, `as`, spreads, shorthand properties, regular expressions,
  duplicate keys) is an error at its location. Comments and trailing commas are allowed.
- Unknown keys are errors everywhere (with a "did you mean" note). Missing `name` or `version`
  is an error.
- Limits, for untrusted input (the registry server reads uploaded manifests): at most 64 KiB
  (checked before reading further), the parser's nesting limit, at most 10,000 values.
- Errors are `velt_common::Diagnostic`s rendered as `package.velt:<line>:<col>: error: …`.
- `velt.toml` is not a manifest. A directory with a `velt.toml` and no `package.velt` is found
  as a package root, and every command reading it fails with "`velt.toml` is no longer read; the
  manifest is `package.velt`" plus the file converted to `package.velt`
  (`vpm::manifest::legacy`). A registry or cache copy, or an archive, that has a `velt.toml`
  cannot be installed or served, and the error says its author must publish a new version.
- `velt manifest --json` prints the validated manifest as JSON in this shape, with the defaults
  filled in (`entry`, `dependencies: {}`, `paths: {}`); the other fields are printed only when
  present.

## Package names

A package's name is its import path: `velt/net/http/server` is what `velt add` installs and what
`import` names (#6262). This section is the agreement between the registry, vpm and the loader.
Where another section still describes less (one-word names), it says what is built today, and changes
with the code.

### Form
- A name is one or more **segments** joined by `/`: `sqlite`, `acme/auth`, `velt/net/http/server`.
  The first segment is the name's **root**. It is what a one-word name always was: a
  lowercase letter, then lowercase letters and digits, words joined by single `-` or `_`, and no
  Windows device name. A segment below it is the same, but may start with a digit, and has a letter
  somewhere: `acme/3d`, `acme/64bit`, not `acme/3` and not `3d` (`is_valid_lower_segment`). No
  segment is a Windows device name (`acme/con` is refused: each is a directory). There are no
  capitals, so no two names differ only by case.
- A digit in front needs no care elsewhere: a symbol escapes it (`velt_vir`'s `mangle`: `3d` is
  `4_33d`, as a length comes before the text), a C library's file name begins with `velt_c_`, and
  what a package builds is a file, `3d` or `3d.exe`.
- A segment has no `.` and a version always has one, which is how a path that holds both is read
  (below).
- A name with `/` has at most 128 characters, and so has every name a registry takes.
- `velt` and `std` alone are nobody's package, and nothing is named `std/…` (the compiler's name for
  std's own modules). `velt/…` is an ordinary name to the manifest reader; who may publish one is the
  registry's to decide.
- The same form serves packages that are never published. An application or a `path` dependency
  usually has a one-word name, and needs no root.
- A Velt name has no `@`. `@scope/name` is an npm package's: a key of `dependencies` may be one with a
  `path`, `git` or `url` source, but not with only a `version`, and a registry refuses one. vpm says so
  before it asks: "`@acme/db` can't come from a registry: names there are `acme/db`"
  (`packages/vpm/src/registry/registry_name.velt`), for `velt add`, an install and `velt publish`.
- Two names that are equal once `-` is written `_` are one name to a registry, segment by segment, so
  `my-app` and `my_app` can't be two roots.
- The **last segment** names what a package builds when nothing else does: the executable, the
  directory `velt new` makes, a `--host` build's directory. `-p <glob>` matches the whole name or the
  last segment.

### Which package an import names
For a specifier that isn't relative or a `#name`, in every source file type, after the `paths` aliases
(which never apply to `velt/…`):

1. **std**, when it is `velt/…` and std has that module.
2. **The importing package's own `dependencies`** (and `devDependencies`, below): the longest name that is the whole specifier or its
   first segments. The rest of the specifier is a module below that package's `src/`; no rest is
   `src/lib`. A transitive dependency is never found this way. The longest match is final: when that
   package has no such module, that is the error, and neither a shorter name nor npm is tried.
3. **npm**, as "npm packages" below says; never for `velt/…`.
4. Otherwise one error for both: no dependency and no npm package provides it. When the specifier is
   an official package's name or below it, the error says "`velt/net/http/server` is a separate
   package: run `velt add velt/net/http/server`".

When a dependency is chosen in the program's own modules and another npm package has the same module,
the dependency wins, with one warning per dependency (#2619). A dependency whose own directory has a
`package.json` too is no other package.

`vpm::PackageGraph::declared` finds the dependency, for a build and the editor alike
(`velt_loader`'s `packages::classify`). The modules of a package are told by its name
(`SourceModule::package`), never by the first part of their path: `velt/net/http/router` and
`velt/db/sqlite` are two packages.

### Clashes
- **A package and a module of another.** `acme` clashes with `acme/auth` when `acme` has a source file
  `src/auth.*` or one anywhere below `src/auth/`; the same for any two names where one continues the
  other. Test files don't count, as no other package can import them. The loader refuses an import of
  either package when both are in the program's graph, whoever depends on them, naming both and the
  file. The root package is left out: nothing imports an application by its name.
- A registry refuses to publish either side of such a pair. It compares the version being published
  with the newest version of the other that isn't yanked, so a package can move a module out into a
  package of its own: publish the version without the module first. It takes the module paths from
  the uploaded archive, and keeps them where it likes; the index doesn't carry them.
- **A package and std.** An import of such a package is refused. No package has the path of a std module, or a path with std modules below it
  (`velt/net` can't be a package; `velt/net/http/server` can, below `velt/net/http`). Std never gains a
  module below an official package's name without taking over the whole package.

### A package std has taken over
A program never has half of a package from each side, so only whole packages move. When std has a
module at a dependency's name (an `index.velt`, as its other files are internal;
`packages/vpm/src/resolve/std_modules.velt`; `velt` asks the compiler where std is):
- a **registry** dependency, direct or transitive, is dropped by the resolver, and `velt install` says
  so for the package's own and its workspace members': "`velt/x` is part of std in velt <version>: the dependency isn't used and can be removed". It
  leaves the lockfile; under `--locked` a lock that still has it needs to be updated, and that error
  gives this reason. The entry may stay in `package.velt` for older toolchains;
- a `path`, `git` or `url` dependency is an error, since dropping a source someone chose would hide
  their code.

### Which registry a root comes from
```ts ignore
registry: "https://registry.example.com",             // everything else
registries: { acme: "https://packages.acme.example" },  // `acme` and `acme/…`
```
- `registries` maps a root (one segment; `velt` is allowed, `std` is not) to a registry URL, with the
  rules of `registry`. Every package under the root, direct or transitive, is looked up there **only**:
  a name missing there is an error, never looked for elsewhere. So a public package can't stand in for
  a private one.
- Roots that differ only in `-` and `_` are one root here too, and may not both be keys.
- Only the root package's applies, or its workspace's, as with `registry`. A member that has either
  field is refused by every command, `publish` too. A dependency's own is ignored.
- `$VELT_REGISTRY` replaces `registry` and the default but never a mapped root's registry.
- `add`, `install`, `update`, `publish`, `yank` and `owner` ask the registry of the name they are given;
  `search` and `login` without a URL ask `registry`. A token goes only to the registry it is stored for.
- A package under a mapped root has its registry's URL in the lockfile (`"registry"`, after
  `"source": "registry"`). When that isn't the one `registries` names now, as in a lock from before the
  field was added, the locked copy in the cache isn't taken: the registry is asked, and must have the
  locked version with the locked checksum, else installing fails until `velt update`. Under `--locked`
  such a lock needs to be updated.

### Where a name goes
`<name>` is written with its `/`s wherever it is a path, and with `.` for each `/` where it has to be
one file or directory name (`<file name>`: `acme.auth`; no segment has a `.`, so no two names share
one, and a one-word name is unchanged).

| Place | Path | `acme/auth` 1.2.0 |
|---|---|---|
| HTTP API | `/api/v1/<name>/…` | `/api/v1/acme/auth/1.2.0` |
| A registry's static index | `index/<name>.json` | `index/acme/auth.json` |
| A registry's archives | `blobs/sha256/<hex>` (no name in it) | |
| A registry directory: index, owners | `<dir>/<name>/index.json`, `owners.json` | `acme/auth/index.json` |
| … a version, its native bundles | `<dir>/<name>/<version>/`, `<version>.native/<triple>/` | `acme/auth/1.2.0/` |
| The package cache | `<cache>/<file name>-<version>/` | `acme.auth-1.2.0/` |
| … native bundles | `<cache>/native/<file name>-<version>/<triple>/` | `native/acme.auth-1.2.0/…` |
| … C sources of git and url packages | `<cache>/git-native/<file name>/…`, `url-native/…` | `git-native/acme.auth/…` |
| A C library built from `sources` | `velt_c_<file name, - as _>__<lib>` | `velt_c_acme.auth__<lib>` |
| `package.velt`, `velt.lock.json`, `allowNative`, index entries | the name as it is | `"acme/auth"` |

- The cache is flat because `<cache>/native/`, `git/` and `url/` are its own: a package `native/x`
  would land among the bundles.
- In a registry directory, `<dir>/acme/` holds both the package `acme` and the directories of the
  packages under it. They don't meet: a version and the registry's own files have a `.` in
  their names, and a segment has none.
- A package with a `/` in its name may have `native` code (`@scope/name` still can't).

**Reading an API path.** The name is not percent-encoded (`%2F` in one is a 400). After `/api/v1/`:
1. if a part has a `.`, the first such part is the version: the name is everything before it, and what
   follows is nothing, `yank`, `readme` or `native/<triple>`;
2. else, if the last part is `index` (`GET`) or `owners` (`GET`), the name is everything before it;
3. else, if the part before the last is `owners` (`PUT`, `DELETE`), the last is a user and the name is
   everything before `owners`.

A user's name has no `.` either, whatever it starts with (a GitHub login may start with a digit), so
the same place in a path can't be read two ways, and `index` and `owners` may be segments:

| Request | |
|---|---|
| `PUT /api/v1/acme/owners/4bob` | adds the user `4bob` to the owners of `acme` |
| `PUT /api/v1/acme/owners/1.2.0` | publishes `acme/owners` 1.2.0 |
| `PUT /api/v1/acme/owners/owners/4bob` | adds `4bob` to the owners of `acme/owners` |
| `GET /api/v1/acme/index/index` | the index of `acme/index` |
| `GET /api/v1/acme/owners` | the owners of `acme` |

A part without a `.` where a version belongs (`GET /api/v1/acme/latest`) is a 400.
The paths that are not a package's (`search`, `token`, `login…`) have none of these shapes. One-word
names have the paths they always had.

### Who owns a name
- Publishing the first package under a free root claims the root for the publisher. Only a root's owners
  add packages under it.
- **A root's owners are the owners of the name that is the root alone**, whether or not a package of
  that name is published: `GET /api/v1/acme/owners` and `<dir>/acme/owners.json` are the root `acme`'s.
  There is no second list and no path of its own for roots (`/api/v1/scopes/…` goes).
- A package under a root starts with its publisher as owner. Its owners publish its versions and change
  its owners; the root's owners may do both for every package under the root.
- A registry can reserve roots, which are then given out by hand: `velt` and `velvet` (the project's),
  and misleading names such as `node` and `core`. That is the registry's list, not the manifest
  reader's, so a private package called `core` stays valid.
- A registry with accounts records owners by the account's id, and shows names.

## `devDependencies`
Entries as in `dependencies`, in every form. They are what the package's own tests, benches and tools
import.

- **Who has them.** The package that is built, and each member of the workspace at hand for its own
  builds. They are never followed for a package that somebody depends on, wherever it is from:
  `ResolvedPackage.devDependencies` (`packages/vpm`) is filled for members alone, and `vpm::local`
  follows the root's.
- **Who may import them.** Nothing that reaches a user of the package: no module it **exports**, not its
  `entry`, and no file of the package that one of those imports, directly or not. Everything else in
  the package may: `tests/`, `bench/`, `tools/`, any file outside `src/` that nothing exported needs.
- **What is exported.** A package exports by path: `acme/auth/token` is `src/token` of `acme/auth`. So
  every source file below `src/` is exported, except test files (`*.test.velt`, `*.test.ts`,
  `*.test.tsx`), which no other package can import. A tool that needs a dev dependency lives outside
  `src/`. A package without a `src/`, with all its files in its root, exports nothing by path: only
  its `entry` and what that reaches count.
- **Where it is an error.** At the import, in every check and build, for the modules that program loads
  (`velt_loader`'s `dev_imports`; the editor shows it too). `velt publish` looks at all that is
  exported, whether a program loads it or not (`veltc publishable`), before it sends anything.
- A name is in one of the two lists, and never the package's own name; both are manifest errors.
- `velt publish` leaves `devDependencies` out of the published `package.velt` (`published_manifest.velt`),
  and the index doesn't have them. The published files are `src/` and no `tests/`; a test file under
  `src/` goes along, and one that needs a dev dependency doesn't run there, which its error says.
- The lock has them among the packages of the root, or of a member (`dependencies` of its entry).
  `allowNative` is asked for them as for any.
- `velt add --dev <pkg>` adds one. A name that is in the other list moves, for `velt add` without
  `--dev` as well. `velt remove` takes a name out of whichever has it.

## `package.local.velt`
A file that isn't committed, whose fields go before `package.velt`'s in every build on this machine:

```ts ignore
export const local: LocalPackage = {
  dependencies: { ui: { path: "../../lib/packages/ui" } },
  build: { cpu: "native" },
};
```

- **One merger.** `packages/registry-core/src/manifest/local_file.velt` reads a file and merges its data
  into a manifest's; `packages/vpm/src/local/` finds the files, and the install puts the merged manifest
  into its record, from which the compiler takes it. A compiler without a package manager uses no local
  file. The editor's messages are of `vpm::manifest::read::local_problems`.
- **What goes before what.** Objects are merged by key; anything else, and one entry of `dependencies`,
  `devDependencies` or `imports`, is replaced as a whole. A name `package.velt` has in one of its two
  lists stays in that one.
- **What it can't have:** `name`, `version`, `velt`, `registry`, `registries`. It alone has
  `nativeFromSource`: the packages from a repository or an archive whose sources may be built here
  (`true`: all), as `VELT_NATIVE_FROM_SOURCE=1` allows for one command.
- **Where.** Beside `package.velt`, and in every folder above; the nearest goes first. One above has
  `dependencies` alone, and changes only what the package or one it uses names. In a workspace the
  members have one resolution, so the file with dependencies is beside `velt.workspace.velt`, and one
  beside a member has the other fields. Only those of the package that is built count.
- **Not where other users have a say** (`packages/vpm/src/files/rights.velt`, the one place with this
  rule but for the compiler's twin of it for `velt.workspace.velt`). A file isn't used, and the line on
  stderr says so, when every user may write to it, to a folder above the package on the way to it
  (`/tmp`) or to the folder its link leads to, or when it belongs to somebody who is neither the
  administrator, the owner of the package's folder, the user who runs velt nor the owner of a folder on
  the way (who may replace the package as well: a container's administrator in a user's repository, a CI
  job in the runner's folder). When the package's own folder is open to all, as everything is on some
  mounted disks, the letters say nothing: the owners decide, and the file must belong to one of the last
  two. The rights are asked for only when there is a file. A change of rights alone doesn't make an
  install out of date: `velt install` looks again. On Windows no rights are looked at.
- **A path leads to a whole workspace.** Where a file takes `ui` from a folder that is a member of another
  workspace, every member of that one which the package or one it uses names comes from there too. A
  version that isn't one that is asked for is an error. A path also goes before `"workspace"`, wherever
  the package lies.
- **The lock** is read and never written while a local file changes something: a version it has holds, and
  another one is an error. `velt.lock.json` stays what it is without the file.
- **`allowNative`** may be in the file. What `package.velt` allows from a repository is also allowed from
  the folder a local file has in its place; from another repository or an archive it is not.
- **Who leaves it out:** `--locked`, with a line that says so, and `velt add` and `velt update`, which are
  about what is committed. `velt publish` refuses where one changes the package or anything the lock has
  it built from, for several members before the first goes out. A file that git tracks is refused.
- **What is said.** Each command that builds says in one line on stderr which file changes what
  (`package.local.velt: dependencies.ui, build.cpu`; one above by its full path). Of more than four changes of one file it names the
  first and counts the others; `-v` and `velt install` name all. A `--release` build warns. An error for a
  package that a registry doesn't have says that one on this machine can be named in the file.
- **`--local <file>`** uses that file alone, `--local none` none (`$VELT_LOCAL` for the compiler).
- **`velt dev`** holds the files it started with. A change of one is taken in as one of `package.velt`; one
  that appears later is said, and looked at from the next start. The language server takes in every
  change of one, as of `package.velt`.
- **`velt manifest --json`** has `local`: the `files`, the `places` where one is looked for, and the merged
  `manifest`. It fetches and writes nothing.

## Scoped names
- `name` and the keys of `dependencies` may be scoped, `@scope/name`, each part lowercase
  letters and digits (starting with either) joined by single `-` or `_`, not a Windows device
  name (`vpm::manifest::is_valid_dependency_name`); `is_valid_package_name` refuses them. No
  registry holds one, so a scoped dependency needs a `path`, `git` or `url`. A scoped package can't
  have native code ("a package with a scoped name (`@scope/name`) cannot have `native` code yet").
  `"@scope/name/sub"` imports the dependency's `src/sub`.

## `define`
- `define: Record<string, string>`: name (`[A-Za-z_$][A-Za-z0-9_$]*`) → the source of a literal
  (`vpm::manifest::define_literal`: `true`, `false`, `null`, a non-negative number, a string in
  double quotes (JSON) or in single quotes without escapes). A module is read with the `define`
  of the package that contains it, and the root package's laid over it
  (`velt_loader::PackageResolver::defines_of`): a dependency brings the values its own code
  needs, the program decides where both name one, a dependency never sees another
  dependency's, and the program gets no name from a dependency. That is so in every build,
  `velt build --js` too. The loader parses each non-std module with them
  (`velt_syntax::parse_with`, `ParseOptions::defines`): an identifier expression (or
  shorthand property) of a defined name that nothing in its scope declares
  (`velt_syntax::scope::free_values`) is the literal.
- Ambient declarations: `declare const|let|var NAME: T;` (also `export declare …`) and
  `declare global { [declare] var NAME: T; … }` are returned by `parse_with` in
  `Parsed::ambient`, not as items (`parse_file` keeps reporting them as errors, so the formatter
  never drops them). `declare global { … }` is parsed once, as an `ItemKind::Augment` holding
  its interfaces and namespaces of types (`ItemKind::Namespace`, `ast/blocks.rs`; sema declares
  such a namespace in its module, as a `declare namespace`); only its variables go to
  `Parsed::ambient`, and any other declaration in it is an error. `Ambient::global` marks
  those in `declare global`, and `Parsed::is_module` a source with a top-level `import` or
  `export`: the others of such a module are its own, and those of a declaration file that is a
  module are not read. The loader also reads them
  from the `.d.ts` files of each package it loads a module of (the nearest directory with a
  `package.json` or `package.velt`: its own `.d.ts` files and those below `src/`, skipping
  `node_modules`, `target`, `dist`, hidden and symlinked directories and nested packages),
  ignoring those files' syntax errors. A name a module refers to (`free_values`; any module for
  a global declaration, its own module otherwise) and is read without a `define` of is an error at the
  first declaration in that module's package, or else at the first one there is ("`X` is declared here but has no
  value"); so is a `define` whose literal is not of a `boolean`, `string` or `number` that the package it is for
  declares. Two packages may give one name different types. A value of another type is a warning where it need do no
  harm: a dependency's own that no module of it reads, and the program's at a package that declares the name after another.

## npm packages
`vpm::npm::NpmResolver`. The loader asks it about a bare specifier (one `resolve_spec` classifies as
a package, or rejects, other than `std…` and `velt:…`) that no `paths` alias matches and that is not
a Velt dependency of the importing package. Its answer is a file, loaded like a relative import's
(the importer's origin). Order: `node_modules/<name>/package.json` in the importer's directory and
each ancestor (skipping `node_modules` directories themselves; a symlinked package directory is
replaced by its real path), the nearest ancestor whose `package.json` has that `name`, then the
first ancestor that is a workspace root (`pnpm-workspace.yaml` `packages:`, or `package.json`
`workspaces`; globs with `*`, `**` and `!`; `**` does not enter symlinks; at most
`vpm::npm::workspace::MAX_DIRS` directories are listed, and when a walk stops there, an unresolved
import's error gets `NpmResolver::workspace_note`). Entry: `exports` (Node's
PACKAGE_EXPORTS_RESOLVE: the exact subpath, then the `*` pattern with the longest prefix; conditions
in written order under `vpm::npm::SERVER_CONDITIONS` plus `default`: the targets of `types` and
`velt` are hints, and besides them only the first other matching condition's target is kept, as Node
takes it (`exports::Targets::runtime`, named by the no-source error); targets are tried `velt` hints
first, then the runtime target, then `types` hints; `null` under a matching condition is not
exported), else `types`, `typings`, `main`, `./index`; without `exports` a subpath names that path.
Each target maps to source candidates (`vpm::npm::source_candidates`) and the first existing file
wins; when none exists, the root subpath (`.`, never another) falls back to `src/index.ts`, then
`src/index.tsx`, unless a target of `.` under any condition (`exports::root_targets_any_condition`)
has a source. Errors: a subpath not exported, an `exports` mixing subpaths and conditions, a target
without a source.

## Workspaces
`vpm::workspace` ([workspaces.md](../design/workspaces.md)). `velt.workspace.velt`
(`WORKSPACE_FILE`) at a workspace root is read by the manifest reader
(`manifest::read::read_workspace`: the same data subset and bounds; one `export const workspace:
Workspace = { … }` with `members` (required, non-empty `/`-separated relative globs: `*`, `**` as a
whole segment, `!` to exclude, `"."` for the root; no `..`, `./`, `\`, duplicates), `version`, `velt`,
`registry`, `dependencies` (no `"workspace"` values; no key naming a member)). `Workspace::find`
takes the nearest workspace file at or above a directory; the search ends at one above where another user
has a say, by the rule of `package.local.velt` (`crates/vpm/src/rights.rs`), and who misses the workspace is
told so. A member's `version` may be `"workspace"`
(`manifest::INHERITED_VERSION`): `Manifest::from_path`, `from_dir` and `installed_at` give the workspace's
number (`workspace::member_version`), `Manifest::read` and `parse`, which have the text alone, the word;
the published `package.velt` has the number, and a registry refuses the word. `Workspace::load` lists members with
`npm::workspace::dirs_with` (marker `package.velt`, never entering `target`; literal segments match
entry names exactly, as `*` ones do, on every OS; each positive glob must list a package) and
checks: distinct member names; no `velt`, `registry` or `registries` in a member; a dependency named like a member
is `"workspace"`; every `"workspace"` names a member or a workspace dependency; no cycle of
`"workspace"` `dependencies` between members (one through `devDependencies` is none). Each error is located (`file:line:col: error: …`, via
`manifest::ide::locate` and the globs' spans, `WorkspaceFile::member_spans`). Membership of a
package below a workspace file is decided by its globs alone (`velt_toolchain::members::lists`, also
the launcher's): a package they don't list installs on its own (`Installed::notes` says so) and
keeps its own `velt`. `Dependency::Version("workspace")` (`manifest::WORKSPACE_REQUIREMENT`,
`Dependency::is_workspace`) is valid in any `package.velt`; resolving it outside a workspace is an
error. `Workspace::effective_manifest` replaces it with the member's directory (an absolute `path`)
or the workspace's requirement (a `path` made absolute), and sets the workspace's `velt`,
`registry` and `registries`. `install` (`packages/vpm/src/install/`) of a member, and `installWorkspace`,
resolves all members together (`resolve::resolve_members`: every member is a path requirement of the
root; one version per name), refuses a member's own `velt.lock.json`, writes the lockfile at the
workspace root (members as `"source": "workspace+<dir>"`, `lockfile::WORKSPACE_SOURCE`; path sources
relative to the workspace root), and returns the member's graph: the member first, then the packages
it uses transitively. A package below a workspace file that no glob lists installs on its own. The
launcher's pin (`findPin`, `packages/vpm/src/toolchain/pin.velt`) is the nearer package's `velt`, else its workspace
file's, with the lock beside the file that holds it. A build without `-o` writes to `<package of the
input>/target/velt/` (relative when that is the current directory); its stamp records the workspace
file, the globs' listings, the members' manifests and the root lockfile.

## Git dependencies
`vpm::git`. `DetailedDependency` gains `git`, `branch`, `tag`, `rev` (`Dependency::git` gives the
`GitSpec`); `git::check_fields`: `branch`/`tag`/`rev` need `git` and at most one is given, `rev` is
a full lowercase commit hash (`git::is_commit`, 40 or 64 digits), `git` passes `git::check_url`
(`https`, `http`, `ssh`, `git`, `file` URLs or `user@host:path`; no leading `-`, whitespace, `?` or
`#`; no password, and no user at all in `http(s)`), and with `git` a `path` is `/`-separated plain
directory names (no `..`, root, drive or `:`). A git package's own `path` dependencies become
`Want::Git` of the same URL at `GitRef::Rev(<commit>)` with their directory relative to the
checkout, and must stay inside it (lexically and through symbolic links); so must the package's
directory. A checked-out commit with a symbolic link that resolves outside the checkout (followed
through the checkout's own links, at most 40, its missing parts taken as written;
`git::check_links`) is refused before it enters the cache. The scratch repository is made with
`--template=`, and the checkout runs with `core.hooksPath` at an empty directory. git runs without
`git rev-parse --local-env-vars`'s variables and never prompts; the checkout runs with
`GIT_CONFIG_NOSYSTEM=1`, an empty global configuration, `core.autocrlf=false`, `core.eol=lf`,
`core.longpaths=true`, and `core.symlinks=true` (`false` on Windows: links are files holding the
stored text, which hash as a link's text does elsewhere; Git for Windows would write link targets
with `\`). The links checked out (`git ls-tree` mode `120000`) are listed in `<checkout>.links`
beside the checkout, outside the hashed tree; on Windows, resolving a git package warns about each link
inside it (`git::link_warnings`, printed with the yanked versions by `velt install` and builds).
Lock query values percent-encode `%`, `&`, `=`, `#` and `?`. Resolution (`resolve::Want::Git`,
`Source::Git { spec, commit, checksum, dir }`) takes the commit the lockfile records for an equal
spec, else `git ls-remote` of the ref (an annotated tag's `^{}` commit), and checks it out with
`git::checkout` (a shallow fetch of the commit into a scratch bare repository, checked out into a
staging directory, renamed into place; `GIT_TERMINAL_PROMPT=0`) below `<cache>/git/<repo>/`
(`<repo>`: the first 10 bytes of the URL's SHA-256 as 20 hex digits). A dependency without a
`path` has the commit's whole tree, in `<commit>/`. One with a `path` has a **sparse checkout**
(`git::sparse`, `Source::Git::sparse`), in `<commit>-<the first 6 bytes of the path's SHA-256>/`:
the files keep their places in the repository (`<checkout>/<path>/…`), and the checkout holds
the `path`, through the commit's links where it goes through one (the directory it leads to, and
each link on the way as a step); each directory above it's `package.json`, `pnpm-workspace.yaml`
and `node_modules`, with the package directories of each npm workspace rooted there (its
patterns read as `npm::workspace` reads a checkout's, over the directories whose paths have no
`\` or `:`); what the symbolic links in those lead to in the commit (the target and each link on
the way, followed in the commit's listing as `check_links` follows a checkout's; one that leaves
the repository or loops is refused); and the `.gitattributes` of each directory above any of
those, which git applies to the files below. A commit with a file path that has an empty, `.` or
`..` part is refused, and so is a `path` the commit doesn't have. Its fetch is also partial
(`--filter=blob:none`, then the files wanted by id). A server without partial fetches sends
every file; a git that can't fetch partially, can't list what was left out or can't ask by id,
and a server that won't send by id, get the commit fetched whole; the checkout is the same.
`<checkout>.only` beside it lists the URL and the paths held, and a relative import that isn't
found gets a note from `git::sparse::outside` when it names a file outside them. A git package's
`path` dependencies are packages of their own, each with its own sparse checkout. The lock's
`source` is `git+<url>[?branch=|tag=|rev=…][&path=…][&sparse=1]#<commit>`
(`GitSpec::locked_source`/`parse_locked`; `sparse=1` only with `path`), and its `checksum` is
`git::tree_checksum` of the checkout (every file, path order, `contents::checksum`'s encoding;
symbolic links by target): the whole tree's, or with `sparse=1` the sparse checkout's. A locked
package is checked out as its `source` says, so a lock without `sparse=1` on a `path` keeps the
whole tree its checksum covers until `velt update` writes it anew. The checksum is checked on
every use as "Fetched trees" below says. Native code of a git package builds only with
`VELT_NATIVE_FROM_SOURCE=1`, from a copy of the package in `<cache>/git-native/<file name>/<commit>/`.
`registry::publish` refuses a dependency with only `git` (a `version` beside it is published as the
requirement). A target without `package.velt` is an npm source (`npmPackagesAt`): the
`package.json` there, plus a workspace root's packages (its globs, each a `package.json`; one
without a `name` is named after its directory, as npm's `map-workspaces` does: `@scope/name` under a
scope directory); a `package.json` that can't be read or doesn't parse and a duplicate name are
errors (paths relative to the target), and a walk cut at `MAX_DIRS` is named when a package isn't
found; the dependency's name must be one of them (else "provides no npm package named …"), its
version is that package's (`0.0.0` without a valid one), and it has no dependencies of its own. It
is `Source::Git` with `npm` (name → directory), locked like any git package, and no package of the
graph (two git dependencies providing one npm name from different repositories, commits or
directories of a commit are an error, `install::check_npm_overlap`; the same directory of one
commit agrees, also from two checkouts, and every dependent gets one of them): each dependent's
`GraphPackage::npm` gets the packages, and the loader resolves a bare import of one in its directory
(`NpmResolver::resolve_in`) before Node's search.

## Archive dependencies
`vpm::url_source`. `DetailedDependency` gains `url`, `sha256` and `strip` (a whole number, 0-16; the
reader's `ValueKind::Num` keeps an unsuffixed integer's value); `Dependency::url_spec` gives the
`UrlSpec { url, sha256, strip, subdir }` (`subdir` is `path`). `url_source::check_fields`: `sha256`
and `strip` need `url`; `url` needs `sha256` (64 lowercase hex digits), not with `git`, `branch`,
`tag` or `rev`; `path` is a `/`-separated directory inside the archive; `url` passes
`url_source::check_url`: a lowercase scheme, `source_url::check_downloadable` (what an `allowNative`
prefix comparison would refuse) and `https`, or plain `http` to this machine, which only a manifest
the root controls may name (`dependency_requirements` refuses it in a fetched one). The resolver's
`Want::Url`/`Source::Url { spec, checksum, dir }`: `url_source::checkout` downloads the archive
(`url_source::fetch`: each redirect hop's scheme, host, credentials and path checked as the first
URL, not its query, which is the server's, such as a storage service's signed one; plain `http` only
after `http`; a `Location` absolute only when it starts with a scheme, otherwise resolved; no
fragment sent; at most `MAX_ARCHIVE` = 512 MiB read) unless `<cache>/url/<sha256>/` holds it for
this URL, checks the SHA-256 of the bytes, extracts it there with `extract`
(`packages/vpm/src/extract/`), and records in `<sha256>.verified` the raw tree's checksum, each URL whose
bytes hashed to it, and its links, before the tree is renamed into place, so a raw tree never lacks
its record. One found without a record is replaced only once this URL's bytes are downloaded,
checked and extracted (`extract::Place::Replace`: the old tree moved aside in one rename). A cache
hit from a URL not recorded downloads and checks once (the raw tree is keyed by hash alone, and
`allowNative` matches the URL as written); without a lock, a cached raw tree is read in full against
the recorded checksum, so a changed tree never reaches a new lock. All but a hit for this URL run
under the archive's lock (`<sha256>.lock`, `url_source::lock_raw`) and look at the cache again once
they hold it: a concurrent install waits for the first one's tree, and no recorded URL is lost. On a
filesystem without locks they run anyway: two installs that meet there fail with "already exists",
or one URL goes unrecorded and costs one more download. Staging directories a killed extraction left
beside the tree (`.<name>.partial-…`) are removed by the next extraction there once a week old. The
extractor refuses `.git` in any spelling, a directory git would take for a repository by its
contents (`HEAD` with `objects` and `refs`, or with `commondir`) under any name, a name over 255
bytes, Windows short names (`A~B~CD~1` too) and device names (`CLOCK$` too), names that differ only
by case, normalisation or a code point HFS+ ignores (`extract::names::clash_key`), and a gzip stream
of more than 1,024 members holding under 4 KiB each on average (`extract::tar::Members`). A query
parameter named like a credential (`token`, `sig`, `X-Amz-Signature`, …) gets a warning
(`url_source::credential_warning`), once, when the lock first records the URL: it is written to the
manifest and the lock. Then it goes `strip` levels down (each the only entry at its level) and into
`path`, which must stay inside; `git::check_links` checks that directory's links again from it. The
lock's `source` is `url+<url>[?strip=n][&path=…]#sha256:<hex>` (`UrlSpec::source`/`parse_source`,
`&=#?%` escaped), its `checksum` the chosen directory's `git::tree_checksum`, checked as "Fetched
trees" below says. A url package's `path` dependencies are other directories of the same archive
(`Want::Url` with the same hash), never outside it. Native code builds only with
`VELT_NATIVE_FROM_SOURCE=1`, from a copy in `<cache>/url-native/<file name>/<sha256>-<strip>[-<path>]/`.
`registry::publish` refuses a dependency with only `url`. A tree without `package.velt` is an error
(archives provide no npm sources). `velt add <url> [--path <dir>]` (`url_source::entry_for`)
downloads once and writes `{ url, sha256, strip?, path? }` under the package's own name, refusing to
replace an entry of that name from another source or hash (`url_source::check_replace`), and prints
the install's warnings. Any `<scheme>://` argument is a URL: `http`/`https` in another case reaches
`check_url`'s "lowercase" error, another scheme is refused by the CLI, never looked up in the
registry.

**Fetched trees** (git checkouts, archives' package directories) are checked against the lock's
checksum through a stamp in `<cache>/stamps/` (`vpm::tree_stamp`): the checksum with fingerprints
of the tree's metadata, taken before it is read, and not written for a tree changed within 3 s
of now. `InstallOptions::tree_check` says how much is looked at:
- `TreeCheck::Files` (`velt install`, `update`, `add`, the default): every entry's name, type,
  size, mtime and, on Unix, ctime; the tree is read in full when they differ.
- `TreeCheck::Directories` (a build, `Project::open`): only the directories' times, so a file
  added, removed or renamed is seen but an edit in place is not. Whenever the program is loaded
  again (a build that is no longer a no-op, `velt check`), the driver runs
  `PackageGraph::verify_fetched` (every file) first.
- `TreeCheck::Bytes` (`velt install --locked`): every byte, whatever a stamp says.

A changed tree's error names what to delete to fetch it again: the git checkout, or for an
archive its raw tree `<cache>/url/<sha256>/` (`tree_stamp::Fetched::fetched_at`), never only the
package directory inside it, which the record would still vouch for.

## One source per package, and `allowNative` by source
`packages/vpm/src/resolve/` and `install/allow_native.velt` decide; `vpm::manifest::allow_native` and
`vpm::source_url` are the compiler's reading of the entries.
- **Who wins.** A requirement is the root's when a manifest the root controls wrote it: the
  root's, a workspace member's, or a path package's (only those name a `path`: a git package's
  paths become its repository, a registry package has none). The solver takes the root's
  requirements first (`Requirement::root`). A transitive requirement of the same name from
  another source (`same_source`: registry, the same directory, the same git spec, or the same
  archive by hash with the same `strip` and `path`, from whichever URL) is replaced
  by the root's entry when its version still fits (else "this package's entry for `x` gives …,
  which … does not accept"), and `Resolution::overrides` records it (`Override { by, wanted }`).
  Two of the root's entries that disagree, or two transitive ones the root doesn't settle, are an
  error: "`x` is asked for from two sources (…)", each requirement with its chain.
- **The lock** records an override as the package's `"overrides": ["<package that asked>", …]`
  (sorted, optional); `velt install` prints a note per overridden package when it resolves
  (`Installed::notes`), not builds.
- **`allowNative`** entries are a name (`AllowedFrom::Root`: the registry or a path source) or `{
  name, git }` (that repository at any commit and directory) or `{ name, url }` (archives under an
  https prefix, matched by `prefixMatches` against the url source's URL as written; a
  refusal suggests the URL's directory, and none when that can't be a prefix, such as plain `http`
  to this machine). Read with each check at its value: `git` through `source_url::git_identity`,
  `url` through `source_url::check_prefix` (a path under the host, no credentials, query, fragment,
  characters past ASCII, `.`/`..` segments or one starting with `..` and empty segments but a
  trailing `/` (each judged before a `;`), backslash, a host with `%` or a `:` outside `[…]`, or an
  escape that isn't two hex digits or decodes to a control byte, `.`, `/`, `\`, `;`, `?`, `#`, `%`
  or a byte past ASCII (`%20` is allowed); a matched URL is held to the same); an object needs
  `name` and exactly one of the two. After resolution, a package with native code whose entries all
  name another source is an error naming both sources and the entry to add; an unlisted one's error
  suggests `{ name, git }` for a git source. Git URLs compare in one form (scheme and host
  lowercase, default port dropped, `user@host:/path` as `ssh://user@host/path` and a home-relative
  `user@host:path` as `ssh://user@host/~/path`, a trailing `/` and a `.git` ending the last
  segment's name removed); prefixes match whole path segments, compared as written in the manifest,
  before redirects or mirrors. `velt.lock.json`'s `allowNative` holds the entries as written (a
  string, or an object with `name` first), sorted. The compiler's check
  (`PackageGraph::allows_native`) stays by name: install has checked the sources.
- **Changed native code.** `velt install` and `velt update` print "native code of `x` changes:
  <old> → <new>" for each package with native code whose locked version, source or checksum
  changed (`install::native_changes`).

## Fields
- `name` (`vpm::manifest::is_valid_package_name`): see "Package names". No segment has `__` or `.`,
  so a C library's file name `velt_c_<package>__<library>` says where the package's name ends, and
  `rt`, `sig` and `native` are ordinary names.
- `import ... from "json"` / `"json/sub"` resolve through `dependencies` ("Which package an import
  names"); `"./x"` never does.
- `paths`: a bare specifier matching a pattern resolves to the target, relative to the package
  root, before `dependencies` are consulted (`"velt/x"` and `"./x"` are never aliased). A
  pattern has at most one `*`, at its end, and so has its target (both or neither); the longest
  matching pattern wins (like TypeScript's `compilerOptions.paths`, but one target per pattern).
  Targets must stay inside the package (no `..`, not absolute). Each package's aliases apply to
  its own modules only (`vpm::PackageGraph::path_alias`).
- `imports`: conditional imports, Node's `imports` field (`vpm::imports`). A key is `#` and
  `/`-separated segments of `[A-Za-z0-9_-]`; a value is a file or an object of conditions to files,
  kept in the order written (`Manifest::imports`, `GraphPackage::imports`). Conditions are the
  built-in `vpm::imports::CONDITIONS` (`native`, `ios`, `darwin`, `android`, `linux`, `win32`, `x64`,
  `arm64`, `wasm`, `wasi`, `js`, `browser`, `development`, `default`; an iOS build has `ios` and `darwin`, an Android
  build `android` and `linux`, so `ios` after `darwin` or `native`, and `android` after `linux` or
  `native`, is an error: it never applies; `browser` is the condition of `velt build --js`, which no
  target sets: `js` is WebAssembly in a JavaScript host, a server's too; `development` is the condition
  of everything but a `--release` build (below); `x64` and `arm64` are a native
  target's processor, Node's `process.arch` names) or any name spelled as a host package's condition (a
  lowercase letter, then lowercase
  letters, digits and `-`; Node's custom conditions), which only a `--host` build for that host
  package has (the root package's condition that is neither built-in nor a dependency's host
  condition is warned about when the project opens, `vpm::host::unreachable_conditions`; std's map
  takes only built-in ones); `default` comes last; files are `./`-relative, below `./src/`, with a
  source extension. A build's conditions come from its target and, for `velt build --host
  <package>`, the host package's `condition` (`vpm::imports::conditions`); the first variant whose
  condition it has is the module a `#name` import of the package's own modules loads
  (`loader::conditional`). The standard library's map is `std/imports.velt` (`export const imports:
  Imports = { … }`, read by `vpm::manifest::read::read_std_imports`, files relative to `std/`). Not
  supported, each a manifest error: `#x/*` patterns, nested condition objects, arrays, `null` and
  bare-package targets, misspelled conditions. An npm package's `#name` resolves through its
  `package.json` `imports` (`NpmResolver::resolve_import`, Node's PACKAGE_IMPORTS_RESOLVE,
  `SERVER_CONDITIONS`; a target naming another package is an error), never a Velt package's map. The
  importer's package scope is its nearest `package.json` (`NpmResolver::package_scope`); it is an
  npm package's (`loader::conditional::npm_scope`) outside every Velt package, and inside one unless
  it is the Velt root's own or a nameless folder file without `exports` or `imports` that no
  workspace lists (`NpmResolver::is_npm_package`); below `node_modules` and a git dependency's
  provided packages always. Variants are compared through relative re-exports, local `export { a }`
  of imported bindings and `export *` (expanded breadth first, `default` left out; a name two stars
  bring in with different signatures, or a star from outside the package, is an error). A `browser` variant is TypeScript with
  types of its own: only functions that it and another variant both declare are compared, and `velt
  build --js` checks that it has every name a page imports. `velt
  manifest --json` prints a name's variants as `[condition, file]` pairs, in order.
  **`development`** (`vpm::imports::DEVELOPMENT`): `velt dev`, `run`, `test`, `check`, the language
  server and a plain `velt build` have it, `velt build --js` too; the same commands with `--release`
  don't. The command alone sets it, on every target, for the packages a program depends on as for the
  program's own, each by its own map: `"#inspector": { development: "./src/inspector.velt", default:
  "./src/empty.velt" }` keeps a developer's tool out of what is released. It is one condition more, so
  the order written decides beside a target's (`native` before it hides it in a native build). `velt
  check` checks the development file; the other one is compared with it, as all variants are, and is
  checked by the release build that takes it, which a CI should make. What is kept between builds is
  kept for each: a build's stamp and the key of what it makes hold `release`, a unit with packages
  holds the files it was made of. Std's map can't name it (an error), so std's unit is one for both
  (`driver/units_key.rs`). A velt that doesn't know it takes it for a host package's condition, which
  no build has: it uses `default`, with the warning for such a condition in the root package.
- `hostModules`: the JavaScript of the host modules the package's `declare host("m")` functions
  import, `Record<string, string>` (`Manifest::host_modules`, `GraphPackage::host_modules`,
  `vpm::host_modules`). A key is a module name: not empty, no control characters, not `__proto__`,
  not `velt` and not `velt:…` (the runtime glue's own). A value is one ES module, `./`-relative,
  `/`-separated, below `./src/` (an archive carries only `src/`), named `.mjs` or `.js`; its default
  export is a function that makes the module's functions ([workers.md](workers.md)). Used by `velt
  build --host <package>`, which copies the files of the modules the program calls into its
  directory; a package provides only modules its own modules declare, and each module comes from one
  package (checked by the build, not the reader). `to_velt` writes it after `imports`; `velt
  manifest --json` prints it when present.
- `host`: makes the package a host package, which `velt build --host
  <package>` builds for (`Manifest::host`, `GraphPackage::host`, `vpm::host::HostConfig`). The
  compiler knows no platform; this object is all a platform is: `target` (a triple; the build
  checks it is one the JavaScript glue runs), `condition` (spelled as a condition, not a
  built-in one), `entry` (a `.mjs`/`.js` module below `./src/` whose file name is not one the
  build writes: `program.wasm`, `velt_web.mjs`, `velt_threads.mjs`, `velt_serve.mjs`, `velt_modules.mjs`, `hosts`,
  `.velt-host`, and the by-products `program.o`, `program.entry.o`, `program.wasm.build-stamp`,
  `program.wasm.link-stamp`; `vpm::host::BUILD_FILES`), and `scaffold` (optional: a
  `/`-separated path inside the build's directory, every component a name (no trailing `/`),
  whose first component is neither one the build writes nor the entry's name (both compared
  without ASCII case), → a file below `./src/`; `{{name}}` in it
  becomes the program's name). Missing `target`, `condition` or `entry`, or an unknown key, is
  an error. `to_velt` writes it after `hostModules`; `velt manifest --json` prints it.
- `tools`: programs for the command line of the projects that depend on the package, `Record<string,
  string | { entry, description? }>` (`Manifest::tools`, `vpm::manifest::tools`). `velt <name>` runs one
  there, and `velt tool <package> <name>`. One runs only when somebody types its name: reading the
  field builds and runs nothing, whoever reads it. A name is one segment of a package's name, of at most
  64 characters; two that differ only in `-` and `_` are an error. `entry` is a `/`-separated path below
  `src/` without `.` and `..` (an archive carries only `src/`), a `.velt`, `.ts` or `.tsx` file. The
  string form is an `entry` alone. `description` has the rules of the package's. A publish, and the
  registry, refuse a package without a file its `tools` name, spelled exactly so. A
  `package.local.velt` can't have the field. `to_velt` writes it after `host`, a tool without a
  description as its string; `velt manifest --json` prints each as an object, when there are any.
- `entry` is a `/`-separated path inside the package (not empty, not absolute, no `..`).
- `description`: one line of at most 300 characters (Unicode scalar values), no
  control characters, no leading or trailing whitespace, not empty. `keywords`: at most 10
  distinct entries, each `[a-z0-9][a-z0-9-]{0,31}`, order kept, not empty. Both optional; an empty
  string or array is an error saying to remove the field. `to_velt` writes them after `version`
  and `velt`, and `velt manifest --json` prints them when present.
- A library package exposes `src/lib.velt` (entry for importers); `src/main.velt` makes it runnable.
- `velt.lock.json` (generated JSON: `{ "version": 1, "velt": "<version>", "packages": [...] }`,
  pretty-printed, stable key order, trailing newline) pins exact versions + content hashes, and
  (optional; [#960](https://github.com/velt-lang/velt/issues/960)) the toolchain version that builds
  the package: for a package with a `velt` requirement only (none otherwise, and a recorded one is
  dropped): `velt install` writes the running version into a new lock, keeps the recorded one unless
  `update` runs or the requirement no longer accepts it (then it writes the running one), and under
  `--locked` neither adds nor changes it and fails when they differ: "`velt.lock.json` pins velt
  <locked>, but this is velt <running>, and --locked was passed: …", or, when the requirement no
  longer accepts the locked version, "… which the package's velt pin "<req>" no longer accepts, and
  --locked was passed: run `velt install` (or `velt update`) without --locked to record velt
  <running>". A `velt` that is not a semver version is an error when the lock is read; a package
  with a `velt.lock` (TOML) and no `velt.lock.json` gets an error saying to run `velt install`. A
  local directory registry (`$VELT_REGISTRY` set to a directory) is laid out as
  `<dir>/<name>/<version>/`; the cache is `~/.velt/cache`.

## The default registry
The registry, first match wins (`vpm::Locations`): `$VELT_REGISTRY` set to an `http(s)://` URL; the
root package's (or workspace's) `registry`; `$VELT_REGISTRY` set to a directory, a local directory
registry; else the public registry `https://registry.veltpm.com`
(`vpm::locations::DEFAULT_REGISTRY`). A package whose root is in `registries` comes from that
registry instead (`Locations::for_name`; "Which registry a root comes from"). So `velt add`, `install`, `publish`, `yank`, `owner` and
`search` ask https://registry.veltpm.com unless one of those names another. A member of a workspace
(listed by its globs) uses the workspace's `registry` in every command, and so does a command run in
the workspace's root (`Locations.forDir`). Errors name the registry asked: its URL, or a
local registry's directory. `velt.lock.json` records no registry: a locked registry version that the
requirement still accepts but the registry asked doesn't have is an error ("`<name>` <version> in
velt.lock.json is not in the registry `<registry>`; was it locked from another registry? …"), never
a silent pick of another version; `velt update` re-resolves. A registry requirement that the locked
version still meets, with that version in the cache under its locked checksum, asks no registry
(#2840): its dependencies are its cached `package.velt`'s and its native libraries the lock's, so a
locked project whose packages are all cached installs, builds and runs offline or with the registry
down (no yank warning then). When that leaves no solution, resolution runs again with every version
the index has; offline, the error of the first try comes first. Anything else reads the index; a
registry that can't be reached (no connection, no answer) fails with "cannot reach the registry
<url> to read the index of `<name>`: …", then why `<name>` needs it (not locked yet; not cached, its
cached copy altered, or no longer accepted) and to run `velt install` once it can be reached; an
answer that can't be read is "the registry <url> sent an index for `<name>` that can't be read: …".
A dependency name an index lists that isn't a valid package name (`../x`) is refused before anything
is fetched ("the registry `<url>` lists a dependency `<dep>` for `<name>` <version>, which is not a
valid package name; …"). Every registry package fetched is checked against its index entry: the
dependencies the index lists (and resolution followed) must be its `package.velt`'s, by name and
requirement (as `semver::VersionReq`), else "the registry `<url>` lists other dependencies for
`<name>` <version> than its package.velt declares: …" and nothing is installed. A locked version
whose checksum changed is that checksum error under `--locked` too, before "needs to be updated".
When nothing names a registry and `$VELT_HOME/registry` holds packages, `add`, `install`, `update`
and `publish` warn that it is not used unless `VELT_REGISTRY=<dir>` names it, and `velt doctor`
shows that as a warning. `velt registry serve` and `velt registry user|owner` work on a directory:
`--dir`, else `$VELT_REGISTRY`'s directory, else `$VELT_HOME/registry`.

## Remote registries
```ts ignore
registry: "https://registry.example.com",
```
- `private: true`: `velt publish` refuses the package before it builds or reads anything of it,
  `--native-only` too, whichever registry it would go to. A package with it can still be a `path` or
  `git` dependency. The client checks it, not the registry.
- A root package's `registry` URL (or `$VELT_REGISTRY` set to an `http(s)://` URL, which takes
  precedence) replaces the default registry (and a `$VELT_REGISTRY` directory) for resolution, `velt
  add`, `velt install` and `velt publish`. Protocol (`velt registry serve`,
  packages/vpm/src/registry/remote_registry.velt): `GET <url>/api/v1/<name>/index` → `index.json` (`{ "versions": [...]
  }`, `application/json`; a registry directory with an `index.toml` and no `index.json` is an
  error); `GET <url>/api/v1/<name>/<version>` → package archive; `PUT` the same path with the
  archive and `X-Velt-Checksum: sha256:…`.
- Users: `<dir>/.auth/users.json` maps user names to the `sha256:` of their tokens.
  While the file exists (even listing no users), every write without `Authorization: Bearer <a
  user's token>` (scheme case-insensitive) is 401; clients send the token `velt login` stored
  for that registry, or `$VELT_REGISTRY_TOKEN` when `$VELT_REGISTRY` names it (`cli.md`), only to an `https://` registry or an
  `http://` one on a loopback host (`localhost`, `127.0.0.0/8`, `[::1]`), and fail otherwise.
  Only a registry without the file is open: every write is allowed. The registry's files are
  replaced atomically (temporary file, synced, then renamed); on Unix `.auth/` is mode 0700.
  Server writes and the administrator's `velt registry user|owner` commands hold an advisory lock
  on `<dir>/.lock`. Removing a user removes it from every `owners.json`. Package and user names
  are never Windows device names (`con`, `prn`, `aux`, `nul`, `com0`–`com9`, `lpt0`–`lpt9`).
- Owners: `<dir>/<name>/owners.json` (`{ "owners": ["alice"] }`). The first user to publish a new
  package owns it (recorded before the version is stored, and taken back if storing fails). Writes
  to a package by a user who doesn't own it are 403, also when an existing package has no owners (on
  a server with users): an administrator assigns them with `velt registry owner add`. `GET
  <url>/api/v1/<name>/owners` → one owner per line; `PUT`/`DELETE <url>/api/v1/<name>/owners/<user>`
  add/remove one (400 for an invalid package name, or a user name that isn't `[a-z0-9][a-z0-9_-]*`, 404
  for an unknown user or a user who isn't an owner, 409 for the last owner, 400 on a server without
  users).
- Roots ("Who owns a name" above; `packages/registry-core/src/server/roots.velt`): the first user to
  publish a package under a free root claims it, in the commit that publishes the package, so a
  publish that fails claims nothing. 403 for a new package under a root the user doesn't own, for a
  reserved root (`NameReservations`), and for one root more than the registry lets an account claim
  (`AuthProvider.rootLimit`; `velt registry serve` has no limit). A root has one spelling (400 for
  another). On a server without users roots have no owners.
- Clashes ("Clashes" above; `server/clashes.velt`): a publish that would give one path to a package
  and to a module of another is a 409, and so is bringing back a yanked version that would. Yanking is
  never refused.
- `velt registry serve` reserves `velt` and `velvet` once it has users: an administrator gives one out
  with `velt registry owner add velt <user>`, before any package is published under it.
- Yank: index entries gain `"yanked": true` (absent when false). `PUT`/`DELETE
  <url>/api/v1/<name>/<version>/yank` set/clear it (owners). Resolution never selects a yanked
  version unless the lockfile pins it; yanked versions stay downloadable.
- READMEs (registry-core servers): `PUT <url>/api/v1/<name>/<version>/readme`
  with UTF-8 text (owners; 512 KiB by default, 413 above) stores a published version's README by
  its checksum (`blobs/sha256/<hex>`, beside the archives), and the version's index entry gains
  `readme: "sha256:<hex>"` (absent when it has none; clients ignore it). Sent again, it replaces
  the earlier one. `GET` the same path → the text, `text/markdown`, 404 when there is none. It is
  not one of the package's files and changes no checksum. `velt publish` to a URL sends the
  package's `README.md` (any case) after the archive; a server without the request (404, 405) is
  skipped silently, and any other failure is a warning (the version stays published).
  registry-core servers answer every `GET` with `Access-Control-Allow-Origin: *`, so a web page
  (the registry's site) reads them from the browser.
- Browser sign-in (offered by a registry service, not by `velt registry serve`; client:
  `packages/vpm/src/login/`, `velt login` in [cli.md](cli.md)). All answers are JSON with `cache-control:
  no-store`:
  - `GET <url>/api/v1/login` → 200 `{"browser": "<page>", "device": <bool>}`. `browser` is the
    page the loopback flow opens (absolute; it may be on another host, e.g. the website); clients
    open only `https://` (or loopback `http://`) pages without `#`. Any other answer (404 from
    `velt registry serve`), or JSON without `browser`: the registry has no browser sign-in, and
    `velt login` reads a token from stdin.
  - Loopback flow: the client makes a `verifier` (32 random bytes, lowercase hex), its
    `challenge` (base64url without padding of the SHA-256 of the verifier's ASCII text: PKCE S256,
    RFC 7636) and a `state` (16 random bytes, lowercase hex), listens on `127.0.0.1:<port>` (any
    free port) and opens `<page>?port=<port>&challenge=<challenge>&state=<state>` (`&` when the page
    has a query). After the sign-in the registry sends the browser to
    `http://127.0.0.1:<port>/callback?code=<code>&state=<state>`, or on refusal
    `…/callback?error=<word>&state=<state>` with `access_denied` (cancelled), `refused` (this
    account can't sign in; the registry's page says why) or `server_error`. The client answers
    only `GET /callback` with its own `state` (compared in constant time), once, and only after
    the exchange below, with a page saying `Signed in to <url> as <user>` or `Signing in failed:
    see the terminal.`; anything else gets 404 and is ignored.
  - `POST <url>/api/v1/login/token` `{"code": "…", "verifier": "…"}` → 200 `{"token": "velt_…",
    "user": "<name>", "expires": "YYYY-MM-DD"}`, or 400 `{"error": "invalid_grant"}` (an unknown,
    used or expired code, or a verifier that doesn't match its challenge). A code is single-use and
    lives 60 seconds.
  - `POST <url>/api/v1/login/device` (empty body) → 200 `{"device_code": "<64 hex, secret>",
    "user_code": "XXXX-XXXX", "verification_uri": "…", "verification_uri_complete": "…",
    "expires_in": 600, "interval": 5}` (RFC 8628 names; the user code is 8 letters from
    `BCDFGHJKLMNPQRSTVWXZ`).
  - `POST <url>/api/v1/login/device/token` `{"device_code": "…"}` → 200 with the token as above
    (once), or 400 `{"error": …}`: `authorization_pending` (poll again after `interval`),
    `slow_down` (polled within 4 s; the client adds 5 s to its interval), `access_denied`
    (declined or refused) or `expired_token` (expired or unknown). Clients keep the interval
    between 1 and 60 s and stop polling after `expires_in` (at most 3600 s).
  - Clients show the `user`, `expires` and `user_code` only when they are 1-64 ASCII letters,
    digits, `-`, `_` or `.`, and refuse a token that is empty, longer than 4096 bytes or contains
    whitespace or control characters; a sign-in otherwise fails without storing anything.
- Search: `GET <url>/api/v1/search?q=<text>` →
  `{"packages":[{"name":"…","version":"…","description"?:"…","keywords"?:["…"]}]}`. The text is
  lowercased and split on whitespace into terms; a package matches when every term is a
  substring of its name, one of its keywords or its description. Ranked by the best tier any
  term reaches (0 the name equals the whole text, 1 the name starts with it, 2 a keyword equals a
  term, 3 the name contains a term, 4 a keyword starts with a term, 5 the description contains a
  term), then by how many terms reach that tier, then by name; at most 50. The version is the one
  `velt add` picks (newest stable not yanked, else newest pre-release not yanked), with that
  version's `description` and `keywords`; packages with only yanked versions are left out.
- Index entries carry the version's `"description"` and `"keywords"` after
  `"checksum"` (omitted when absent), taken from the published `package.velt`, also by the server
  from the uploaded archive (never from request headers).
- Archives (`packages/registry-core/src/archive.velt`) carry `package.velt` + `src/**` (+
  `c-headers.json`, + the license files at the package's root: regular files, not links, named
  `LICENSE`, `LICENCE`, `COPYING` or `NOTICE` in any case, alone or followed by `.md`, `.txt`,
  `.rst` or `.html`, by `-` or `_` and a part such as `APACHE-2.0` or `third_party.txt`, or by a dot
  and a kind such as `MIT` or `LESSER` (`license_names.velt`; not `license.key`;
  for a workspace's member without one, the workspace's: `packages/vpm/src/registry/licenses.velt`, for
  `velt publish` alone, not for what a path or a repository has), + for C `sources` or a Rust `crate`, `native/` and `native-libraries.json`), without `.git/` and build output: any
  `target/` under `src/`, and under `native/` the top one and one beside a `Cargo.toml` (a crate's
  `src/target/` is a module, and ships); an archive with any other path, such as a `velt.toml`, is
  rejected, and so is one without a module its `workers.process` or `workers.perWorker` names, spelled
  exactly so (`velt publish` refuses it before it sends or writes anything). Their checksum is the same content hash `velt.lock.json` records, and every download is
  verified against it before it enters the cache.
- `https://` uses std's TLS with Mozilla's roots plus the PEM certificates in `$VELT_CA_FILE`; `http://` is plain TCP. Requests go through the proxy the
  environment sets (as curl reads it): `https_proxy` / `HTTPS_PROXY` for
  `https://` (a `CONNECT` tunnel, TLS to the origin inside it), `http_proxy` for `http://` (the
  uppercase `HTTP_PROXY` is ignored, "httpoxy"), else `all_proxy` / `ALL_PROXY`; only `http://`
  proxies, with `user:password@` sent as `Proxy-Authorization: Basic`. `no_proxy` / `NO_PROXY`
  (domains with their subdomains, IP addresses, CIDR ranges, `:port`, `*`) and this machine
  (`localhost`, loopback addresses) are reached directly. No redirects or HTTP/2. `velt registry serve` is plain HTTP; deployments beyond localhost
  put a TLS-terminating reverse proxy in front of it.
- Yanked but locked: an install lists the
  selected registry versions that are yanked; the CLI prints `warning: `<name>` <version> is
  yanked (pinned by velt.lock.json)` for each.

## JSX import source
```ts ignore
jsx: { importSource: "sigx" },  // or "velt/jsx" (the default), an "@alias" from paths, or "./ui"
```
- The JSX runtime of the package's modules ([jsx.md](jsx.md) "Choosing the provider"): a module
  containing JSX imports `<importSource>/jsx-runtime`. A `/** @jsxImportSource x */` comment in a
  file (or `// @jsxImportSource x`, which `tsc` ignores) wins; without either the source is
  `velt/jsx`. When a program has errors, contains JSX of a package that names no source, and that
  package depends on one with a `jsx-runtime` (a Velt package, or an npm package it imports or a git
  dependency provides), it is checked once more with that runtime. If errors go away, the first error
  says which dependency has the runtime and what to write, and those that went are left out
  (`veltc`'s `driver/jsx_runtime.rs`). A package that means `velt/jsx` can say so.
- The value is a module specifier: a dependency (`"sigx"`), `"velt/x"`, a `paths` alias, or a
  path starting with `./` / `../`, which is relative to the package root (not to the importing
  file, unlike a pragma). Each package's `jsx` applies to its own modules only
  (`vpm::PackageGraph::jsx_import_source`).

## TypeScript-compatible folders
```ts ignore
tsCompat: ["src/components", "src/models"],
```
- `vpm::Manifest::ts_compat` (`Vec<String>`, in the order written; empty when absent): folders
  whose modules `velt check --ts-compat` without paths and the language server lint
  ([cli.md](cli.md), [tsx.md](../design/tsx.md)). A folder's modules are its source files as
  `vpm::sources::walks_into` walks it (no `target/`, `node_modules/`, hidden, symlinked or
  nested package directories); `vpm::sources::in_folder` decides membership the same way for one
  file.
- The reader's errors, at the value: not an array; an empty array ("remove the field
  instead"); an entry that is not a string; an entry that is not a `/`-separated relative path
  of non-empty parts other than `.` and `..` without `\` or `:` (so no leading or trailing
  `/`); an entry equal to, inside or containing an earlier one, compared ignoring case (an
  overlap on a case-insensitive file system is one on every OS).
- The reader doesn't look at the disk. `vpm::manifest::read::missing_ts_compat_dirs(file, src,
  root)` returns a warning, at its string, for each entry that is not a directory under `root`
  (the language server shows them in `package.velt`); `velt check --ts-compat` fails on one.
- `to_velt` writes `tsCompat` after the other fields but `lint` and `build`; `velt manifest
  --json` prints it when present.

## Lint levels
```ts ignore
lint: { perf: "warn", rules: { "perf/number-double": "off", "ts-compat/default-sort": "warn" } },
```
- `vpm::Manifest::lint` (`Option<LintConfig>`): `perf` (`Option<LintLevel>`, every `perf/…`
  rule; `hint` when absent) and `rules` (code → `LintLevel`, which wins over `perf`; a
  `ts-compat/<rule>` level replaces that finding's severity). `LintLevel` is `off`, `hint`,
  `warn` or `deny` ([cli.md](cli.md) "Lint rules"); std's type is `Lint` with `LintLevel`.
- The reader's errors, at the value: `lint`, or `rules`, not an object; a level that is not a
  string or not one of the four; an unknown key in `lint`. It doesn't check that a code names a
  rule (`velt check` warns about one that doesn't).
- `to_velt` writes `lint` before `build`; `velt manifest --json` prints `{"perf", "rules"}`, each
  only when set.

## Native libraries
Contract: [native_abi.md](native_abi.md).
- `native`: `c` (required) and `targets` (triples from `vpm::manifest::NATIVE_TARGETS`, in a package
  that is only read any triple:
  x86_64/aarch64 Linux GNU, macOS and Windows MSVC; only with `sources` or `crate`, which is
  what `velt publish` builds, with the pinned zig or cargo). `path` and `wasm`, and a `native` without `c`, were a
  Rust crate's library (the old native ABI, removed in #2563): an error saying to use `declare c`.
- `native.c.<library>` (c-ffi.md "Where libraries come from"): `system`, `headers`, `unchecked`,
  and `sources` (`.c` files under `native/`) with `defines` (macro → value), or `crate` (the
  directory under `native/` of a Rust crate with its `Cargo.toml` and `Cargo.lock`, checked
  against a header written from it when it lists no `headers`); a library
  has one of `sources`, `crate` and `system`. A library's own headers are then under `native/`,
  all of which the package ships.
- `native.c.<library>.threads` and the root's `nativeThreads: { <library>: n }` (c-ffi.md "Async
  calls"): the most threads the library's pool runs, from 1 to 4096; the root's wins, and packages
  that give one library different sizes without it are an error when the program is built. A
  dependency's own `nativeThreads` is ignored: only the root's applies, as with `define`.
- Index entries gain `"native_abi": 0` and `"native": { "<triple>": "sha256:…" }` (an ABI above
  0 was a Rust crate's library, refused before download). A published
  target is never replaced; a target may be **added** to a published version
  (`velt publish --native-only`). `velt publish` requires a bundle for every listed target; a
  package that lists none is published as sources, which whoever installs it builds. With
  `native.prebuilt` the package's release has them, and `native-libraries.json` in the package their
  checksums (native_abi.md "In the author's release").
- Local registry: `<registry>/<name>/<version>.native/<triple>/`. Remote:
  `GET`/`PUT <url>/api/v1/<name>/<version>/native/<triple>` (bundle archive, same checksum header
  and token); `PUT` answers 409 for a target already published, 404 for an unpublished version.
  A registry that serves no libraries answers 501, and 400 to publishing a package that has
  `native.targets`, before anything is stored.
- The libraries follow the package, so a publish cut off between them leaves the version without
  some: `velt publish` says which target failed, and `velt publish --native-only` adds what is missing.
  The bundle's metadata is `native.json` (generated JSON); a bundle with a `native.toml` instead
  is refused with an error saying to rebuild it.
- `velt.lock.json` entries of registry packages gain a `"native"` object: target triple →
  bundle checksum, for **every** published target (the lock is the same on every OS). Under
  `--locked`, a locked version keeps exactly its locked targets; a changed checksum of a locked
  target is an error.
- Cache: `<cache>/native/<file name>-<version>/<triple>/` (verified prebuilt bundles) and
  `<triple>-source/` (built from source); `<cache>` is vpm's package cache (`$VELT_HOME/cache`).

## Build settings
```ts ignore
build: { cpu: "x86-64-v3", wasm: { threads: true } },
```
- `vpm::Manifest::build` (`Option<BuildConfig>`): `cpu`, the CPU the program is built for, as
  `velt build --cpu` (`baseline`, `x86-64-v2`, `x86-64-v3`, `x86-64-v4`, `native` or an LLVM CPU
  name). `--cpu` and `$VELT_CPU` take precedence; only the root package's applies
  (`Project::build_cpu`).
- The reader checks only the spelling (lowercase letters, digits, `.` and `-`): "build.cpu `<x>`
  is not a CPU name (such as `x86-64-v3`, `native` or `znver4`)"; the build checks the CPU
  against the target. An unknown key in `build` is an error.
- `wasm` (`WasmConfig`): `threads: true` makes a browser build (`wasm32-unknown-unknown`) one for
  several threads, as `velt build --threads` (docs/internals/design/wasm-threads.md). Only the root
  package's makes a build so (`commands::wasm::thread_target`); a native, a WASI and a `--host`
  build do not use it. A browser build without threads notes the dependencies that have it.
- `to_velt` writes `build` last; `velt manifest --json` prints it when present.

## Toolchain requirement
```ts ignore
velt: "0.1",
```
- `velt` is a `velt_toolchain::Requirement`: a version without an operator (`X`, `X.Y`,
  `X.Y.Z`, optionally with a pre-release) means `~` that version (the newest patch of its minor;
  `"1"` is any `1.x`); any other text is a `semver::VersionReq` (`=0.1.3`, `>=0.1, <0.3`, `^1.2`).
  A value that is neither is an error at the value: "velt `<text>` is not a version requirement"
  (an empty or blank one: "velt the version requirement is empty …").
- `velt new` / `velt init` write `velt: "<major>.<minor>"` of the toolchain that runs them, or
  its whole `<major>.<minor>.<patch>-<pre>` when it is a pre-release
  (`pinFor` of `packages/vpm`): the pin always
  accepts the toolchain that wrote it. `to_velt` writes the field after `version`, and
  `velt manifest --json` prints it as `"velt"` when present.
- Every command that reads the package (`Project::open`, `velt manifest`) warns on stderr,
  `package.velt asks for velt "<req>", but this is velt <version>; it may not build the package`,
  when the requirement doesn't accept the running velt's version and `$VELT_LAUNCHER` is unset.
- The reader only checks the syntax. Choosing the toolchain is the launcher's job (#948), which
  reads this one field with `findPin` (the nearest `package.velt` above the
  working directory; a manifest that does not parse counts as no pin, and the toolchain then
  reports it).
