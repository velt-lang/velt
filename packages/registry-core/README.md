# registry-core

The package registry's rules in Velt ([#1740](https://github.com/velt-lang/velt/issues/1740)): what
a registry accepts, with the definitions `velt` uses, so a registry written in Velt and the `velt`
client agree, and the registry's HTTP API over pluggable storage (`BlobStore`, `MetadataDb`,
`CachePurge`, `AuthProvider`), for the Cloudflare host and for `velt registry
serve` alike ([#1325](https://github.com/velt-lang/velt/issues/1325)).

```ts ignore
import { serve } from "velt/net/http/server";
import {
  MemoryBlobStore,
  MemoryMetadataDb,
  RecordingCachePurge,
  Registry,
  TokenAuth,
} from "registry-core";

const registry = new Registry({
  blobs: new MemoryBlobStore(),
  db: new MemoryMetadataDb(),
  purge: new RecordingCachePurge(),
  auth: new TokenAuth(), // open: anyone may publish until it has a user
});
await serve({ port: 8080 }, (req: Request): Promise<Response> => registry.handle(req));
```

```ts ignore
import {
  readManifest,
  checkName,
  checkPackagePaths,
  contentChecksum,
  isValidPackageName,
  readArchive,
  Version,
} from "registry-core";

isValidPackageName("my-pkg"); // true; checkName("std") says why a name is refused
Version.parse("1.2.3-rc.1").compare(Version.parse("1.2.3")); // negative: a pre-release orders first

const entries = readArchive(body, (path: string): bool => true); // ArchiveError when malformed
checkPackagePaths(entries, null); // only package.velt, license files, src/ and the native crate's directory
const sum = contentChecksum(entries); // "sha256:…", as `velt` records it
const manifest = readManifest(text); // ManifestError when vpm would refuse it
```

- **Names** (`src/names.velt`): package names (segments joined by `/`, each lowercase words joined
  by single `-` or `_` and not a Windows device name; not `std` or `velt` alone), scoped names
  (`@scope/name`) and registry user names.
- **Versions** (`src/semver/version.velt`): semver 2.0 versions, parsed and ordered exactly as the
  Rust `semver` crate does for `velt` (numbers up to `u64`'s largest; build metadata ordered
  too).
- **Requirements** (`src/semver/requirement.velt`): which strings are version requirements
  (`^1.2`, `>=1, <2`, `1.*`), as the `semver` crate parses them.
- **Manifests** (`src/manifest/`): `package.velt` read as vpm reads it, never compiled or run:
  one `export const pkg: Package = { … }` of data (strings, booleans, arrays, objects), every
  field checked; `readManifest(text)` gives a `Manifest` or throws `ManifestError` with every
  problem, and `Manifest.toJson()` is `velt manifest --json`.
- **Archives** (`src/archive.velt`, `src/package_archive.velt`): the `VELTPKG1` archive `velt
  publish` uploads, its path rules (`readPackageArchive` allows the native crate's directory its
  manifest declares, and the license files at the root: `isLicenseFile`), and the content checksum
  of its files.

- **The API** (`src/server/`): `Registry.handle(req)` answers `/api/v1/…` as `velt registry
  serve` does: publishing (`PUT /api/v1/<name>/<version>`, checked before anything is stored),
  downloads, the index, yanking, owners and search. Reads are public, to pages on any site too
  (`Access-Control-Allow-Origin: *` on every `GET`); writes need a user's
  token once the registry has users, and an owner for a published package. `DELETE
  /api/v1/token` revokes the token it carries (`velt logout`). `PUT
  /api/v1/<name>/<version>/readme` stores a published version's README (`velt publish` sends
  it after the archive; an owner may replace it), by its checksum beside the archives, and the
  version's index entry names it (`readme`), so a static site reads it from the static files;
  `GET` answers it. Beyond what vpm
  checks, a publish is refused for paths a client couldn't unpack faithfully on Windows or
  macOS (twice, out of order, differing only in case, characters that aren't printable ASCII, device names,
  characters Windows refuses, a trailing dot or space), for `target` directories and `.git`
  under any spelling, above a size and file-count limit, and for native code where the host
  takes none, or only under roots of its own (`RegistryLimits`). Requests for native libraries answer 501: registry-core does not
  serve them, and refuses a package whose `native.targets` promises some, unless the package's release has them
  (`native.prebuilt`, whose checksums are in the package) or the host says that it
  answers those requests itself (`RegistryLimits.nativeLibraries`, as `velt registry serve` does). A publish reads its body
  and checks the archive before it commits anything, so a stalled or large upload holds up no
  other write. A cache purge that fails after a write is logged and fails nothing: the write
  stands, and the cache shows old answers until they expire.
- **Writes without locks** (`src/server/commit.velt`): a write reads the package's record,
  checks itself against it and commits a change made from that revision (`MetadataDb.commit`,
  compare-and-set). One that lost a race is tried again from a fresh read, after a short random
  wait, and answers 503 after 32 tries. Then the handler writes the package's index file.
- **Static files** (`BlobStore`, `src/stores/static_files.velt`): what clients read, as #1325's
  protocol lays them out, so any static host or bucket can serve them: archives at
  `blobs/sha256/<hex>`, which never change, and each package's index at `index/<name>.json`,
  rewritten after each write with the revision it shows, and only over the copy read and only
  when that copy is older (`BlobStore.putIfTag`), so an older index never replaces a newer one,
  even from a write that stopped half-way. `GET /api/v1/<name>/index` answers that file.
- **Roots** (`src/server/roots.velt`): a name's first segment is its root (`acme` in `acme/auth`).
  The first user to publish a package under a free root claims it, in the same commit, so a root is
  never held without a package; then only the root's owners add packages under it, and they may
  change every package there, beside each package's own owners. The owners of the root are those of
  the name that is the root alone (`/api/v1/acme/owners`), whether or not a package has that name.
  Roots that differ only in `-` and `_` are one. A host may say how many roots an account claims
  (`AuthProvider.rootLimit`). Each commit holds the root to the revision its checks read
  (`PackageChange.rootRevision`) and raises it, so of two claims one commits, an owner removed
  meanwhile adds nothing, and an account's claims made at once don't pass its limit. On an open
  registry roots have no owners.
- **Clashes** (`src/server/clashes.velt`): a package `acme/auth` and a module `auth` of the package
  `acme` would share a path, so a publish of either is refused while the newest version of the other
  that isn't yanked is there. So is bringing back a yanked version that would.
- **Reserved names** (`src/server/reserved.velt`, optional): a host that gives the registry
  `NameReservations` keeps those roots back. One is claimed only by the user an administrator
  approved for it, and the refusal says how to ask.
- **Stores** (`src/stores/`): the interfaces a host implements, and in-memory adapters
  (`src/memory/`) for tests and for trying a registry out. `MetadataDb` holds small rows: a
  record per package (versions, owners, revision), a search entry, and each root's owners; reads of
  an index never reach it.

The compiler reads manifests itself (`crates/vpm`): `packages/velt-cli/tests/readers` checks that both
readers agree over some 10,000 listed and generated manifests, among them ones mutated token by
token.
