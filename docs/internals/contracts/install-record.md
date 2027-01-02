# `velt` and `veltc` — CONTRACT

A toolchain's `bin/` has two programs that belong together:

- **`velt`** (`packages/velt-cli`, on `packages/vpm`) reads the command line, prints the help, and
  does everything that concerns packages, registries, toolchains and target packs.
- **`veltc`** (`crates/veltc`; cargo's target keeps the name `velt`) is the compiler: `build`, `run`,
  `check`, `test`, `dev`, `cache`, `fmt`, `doc`, `lsp`, `native` and `manifest`. `velt` becomes it
  for those, with the arguments as they were given (on Unix by `execve`; on Windows it is a child in a
  kill-on-close job object, whose exit code `velt` ends with).

Both are of one toolchain, so what they ask each other can change with any version. An answer that
isn't understood is an error asking whether they are from one toolchain.

## Finding the other one

- `velt` runs the `veltc` beside it, or `$VELT_COMPILER`.
- `veltc` asks the program in `$VELT_CLI`, which `velt` sets to its own path, else the `velt` beside
  an executable named `veltc`.
- A compiler with neither (cargo's `target/debug/velt`) opens a package whose dependencies are all
  directories, from the manifests alone (`crates/vpm/src/local.rs`). It refuses native code the root's
  `allowNative` doesn't name, and says what it did not check. Any other package is an error saying that
  it needs `velt`. This is how the CLI itself is built: `velt build packages/velt-cli/src/main.velt` with
  cargo's compiler.

## What `veltc` asks `velt`

`velt for-compiler <question>`, run in the package's directory. Its stdout is the answer, or the message
of the error when it ends with another code than 0; its stderr goes to the user.

| Question | Answer |
|---|---|
| `install [--target <triple>] [--locked]` | installs the package and writes its record (below) |
| `index <package>` | the registry's index of the package as JSON, or `null`; the editor's, in seconds |
| `search <text>` | what `velt search --json` prints; the editor's |
| `local` | what `package.local.velt` files make of the package, as JSON: `files`, `places` (where one is looked for) and `manifest`, the text of the merged `package.velt`; it fetches and writes nothing |
| `zig <version>` | the path of the pinned zig, downloaded first when it isn't there |

## What `velt` asks `veltc`

Hidden commands (`crates/veltc/src/cli/internal.rs`), their answer on stdout: `toolchain-info` (JSON:
`version`, `commit`, `releaseTag`, `host` and `std`, its standard library's directory),
`doctor`, `publishable` (whether what the package exports imports only its `dependencies`; the errors on stderr),
`packages` (the project's packages and their tools as JSON, or `null` when they aren't installed as they
are written) and `tool <file> <output>` (builds a tool of one of them as a program of the project), which
install and fetch nothing, `target-packs [--check <dir> <triple>]`, `unchanged-tests <n> <dir>… <args>…` and `playground
glue | build <dir> [--release]`. It also runs `manifest` (the line and column of a mistake in a
manifest), `native headers`, `native build` and `clean --cache`.

## The install record

`<package>/target/velt/install-<triple>.json` (`install-none.json` for a command without a target): the
packages of the last install, so that a build opens them without resolving anything.
`packages/vpm/src/install/record.velt` writes it, `crates/vpm/src/record.rs` reads it, and both have its
`format` (5).

| Field | |
|---|---|
| `format`, `velt`, `commit` | the format, and the version of the toolchain that wrote it and the commit it was built of: another one installs again |
| `target` | the target triple, or `null` |
| `registry`, `cache` | the registry asked (a URL or a directory) and the cache directory |
| `fromSource` | `$VELT_NATIVE_FROM_SOURCE`, `""` when it isn't set |
| `locked` | whether `--locked` accepts the lockfile as it is |
| `workspace`, `members` | the workspace's root, or `null`, and its members' directories |
| `inputs` | every manifest, each place a `package.local.velt` could be, the lockfile, the workspace file and those of other workspaces whose members are path dependencies, each with its SHA-256 (`""` for one that wasn't there) |
| `localChoice`, `localFound` | which local files were asked for (`auto`, `none`, `locked`, a path, or `held:` and those `velt dev` started with), and whether there is one; without one each choice but a path gives the same |
| `localFiles`, `localLine`, `localShort`, `localManifest` | the files that changed something, what is said of them (`localShort`: by a command without `-v`, with many changes of a file counted), and the text of the root's `package.velt` with their fields (`null`: its own) |
| `warnings` | what each command tells the user (a yanked version) |
| `packages` | the graph, the root first: `name`, `root`, `dependencies` and `npm` (name → directory; the root's and a member's own have its `devDependencies` too), `devNpm` (the names of `npm` that only those provide), `fetched`, `checkout`, `prebuilt` and `fromSource` (the directory of its C libraries, or of their sources) |
| `trees` | every fetched tree: `kind`, `dir`, `checksum`, `fetchedAt` |

Paths have `/` on every system.

A record is **current** when its `format` and `velt` are the reader's; its target, registry, cache and
`fromSource` are this command's; its first package is the one that is built (a copied directory brings the
original's record); `locked` is true if the command has `--locked`; the workspace found and
its members are the same; the local files asked for are, if there is one; every input has the hash it had; and every fetched tree passes the check a
no-op build makes (`TreeCheck::Directories`). Otherwise `veltc` asks for `install` and reads it again.
In the background, where nobody asked for it, it doesn't: without a current record it makes nothing. So
`velt install`, `add` and `update` write the record of the package they install.

A record is only a cache. One that can't be read, or names something that is gone, is written again, and
`velt clean` removes it with the rest of `target/`. It grants nothing: it lies in the package's own
`target/`, beside the programs built there, so whoever can write it can already change what runs.
