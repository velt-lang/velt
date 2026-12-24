# velt/db/sqlite

`import { open, Database, Statement, SqliteError } from "velt/db/sqlite"`. The real SQLite engine,
called through `declare c` from plain Velt, with an API close to better-sqlite3. The package also
holds a SQLite engine written in Velt, `velt/db/sqlite/engine`, which reads databases
([docs/engine.md](docs/engine.md)).

```ts ignore
// package.velt
dependencies: {
  // From the Velt repository (there is no public registry yet):
  "velt/db/sqlite": {
    git: "https://github.com/velt-lang/velt",
    branch: "main",
    path: "packages/sqlite",
  },
  // Or a checkout: "velt/db/sqlite": { path: "../velt/packages/sqlite" },
},
```

The package binds the real SQLite engine through `declare c` (`src/sqlite3.velt`): list it in
`allowNative`. SQLite 3.53.2's amalgamation is in `native/` (`sqlite3.c` and `sqlite3.h` as
released; the version and checksums are in `package.velt`), built with the package by the pinned
zig, with the compile options of rusqlite's bundled build: FTS3/FTS5, R-Tree, STAT4, DBSTAT,
column metadata, foreign keys on by default. No system library is needed, and every platform gets
the same SQLite. `c-headers.json` records the check of `src/sqlite3.velt` against `sqlite3.h` on
every target (`velt native headers`, run with `tests/errors/` moved aside). SQLite's
authors put the amalgamation in the public domain (the notice at the top of `sqlite3.c` and
`sqlite3.h`), so using or shipping it carries no licence terms.

A git dependency builds the package's C sources only when you allow it with
`VELT_NATIVE_FROM_SOURCE=1` (it compiles code it fetched): `VELT_NATIVE_FROM_SOURCE=1 velt install`.
A path dependency (this repository's examples use one) builds them the first time, into
`packages/sqlite/target/velt-native/`, and again when they change. The first build downloads the
pinned zig once (about 55 MB, kept for every later build) and then compiles SQLite once, about
25 s on a loaded M-series Mac; later builds reuse the result.

([Packages with native code](https://veltlang.com/docs/book/native-packages/).) The driver is
**synchronous**: a typical query takes microseconds, which is less than handing it to a thread
pool and back would cost. Run a long query inside `spawn(...)`.

- `open(path, opts = {}): Database`. `path` can be a file, `":memory:"` or a `file:` URI.
  Options: `readonly`, `fileMustExist` (throws `SQLITE_CANTOPEN` instead of creating the file),
  `timeout` (busy timeout in ms, default 5000) and `wal` (`journal_mode = WAL`).
- `Database` is a handle, so you can pass it around and capture it in handlers and tasks.
  Methods: `exec(sql)` (a script, no parameters), `prepare(sql): Statement`,
  `pragma(source): string` (first value, for example `"wal"`), `inTransaction`,
  `transaction(fn)`, `begin(): Transaction` and `close()`.
- `Statement`: `run(): RunResult { changes, lastInsertRowid }`, `get<T>(): T | null`,
  `all<T>(): T[]`, plus `runWith(params)`, `getWith<T>(params)` and `allWith<T>(params)`, and
  `close()`. `T` is usually inferred from the annotation (`const u: User | null = s.getWith(…)`).
  A statement releases itself when dropped, and preparing the same SQL again is a cache hit.
- **Parameters** bind as their `JSON.stringify` text would (velt/db's `writeParams` hands
  numbers, strings, bools, `null` and `u8[]` to SQLite directly, without making the text). An object binds
  `:name`/`@name`/`$name` by field name (extra fields are ignored; a missing one throws
  `SQLITE_RANGE`). An array, or a single number or string, binds `?` by position. Mapping:
  integer → INTEGER, float → REAL, string → TEXT, bool → 0/1, null → NULL, `u8[]` → BLOB.
- **Rows** are read by velt/db's `readRows` (as `JSON.parse<T>` would decode them), so a
  column fills the field with the same name
  (rename with `AS`). INTEGER goes into integer fields exactly (all of i64) and into `f64`
  fields, REAL into `f64`, TEXT into `string`, BLOB into `u8[]`, NULL into `T | null`. A row
  that doesn't fit `T` throws `SQLITE_MISMATCH`.
- `transaction(fn)` (`fn: () => T throws E`) commits after `fn` returns and returns its
  result. If `fn` throws, or any operation on the connection failed in the meantime (even one
  `fn` caught), it rolls back and throws that error: the transaction is all-or-nothing. Nested
  calls use savepoints: a failed inner transaction undoes only its own work.
  `begin()` returns a `Transaction` with `commit()` and `rollback()` for explicit control.
- `SqliteError { code, message }`: `code` is SQLite's name, for example `"SQLITE_ERROR"`,
  `"SQLITE_CONSTRAINT_UNIQUE"`, `"SQLITE_BUSY"`, `"SQLITE_RANGE"` (parameters) or
  `"SQLITE_MISUSE"` (closed handle, several statements passed to `prepare`).

```ts
import { open } from "velt/db/sqlite";

class User {
  id: i64;
  name: string;
  constructor(id: i64, name: string) {
    this.id = id;
    this.name = name;
  }
}

async function main() {
  const db = open(":memory:");
  db.exec("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE)");
  const insert = db.prepare("INSERT INTO users (name) VALUES (:name)");
  console.log(insert.runWith({ name: "Ann" }).lastInsertRowid); // 1
  db.transaction(() => {
    for (const name of ["Bob", "Cy"]) {
      try {
        insert.runWith({ name: name });
      } catch (e) {
        console.log(e.code); // any failure here rolls the whole transaction back
      }
    }
    return 0;
  });
  const users: User[] = db.prepare("SELECT id, name FROM users ORDER BY id").all();
  const bob: User | null = db.prepare("SELECT * FROM users WHERE name = ?").getWith(["Bob"]);
  console.log(users.length, bob?.id); // 3 2
  db.close();
}
```

Notes: SQLite has no boolean type. A column declared `BOOLEAN` decodes into a `bool` field; a
0/1 from an expression needs an integer field. `JSON.stringify` writes a whole-number `f64`
such as `3.0` as `3`, so it is bound as INTEGER. A `REAL` column converts it back, but a column
with no declared type keeps it as an integer. A connection is one SQLite connection with a lock
around each call: tasks can share a `Database`, but their statements run one at a time and
inside any transaction that is open. For parallel readers, open one connection per task with
`wal: true`. After `close()` through one copy of a `Database`, every copy throws
`SQLITE_MISUSE` (closing again does nothing). WebAssembly isn't supported (a native library
can't be used there).

## Layout

- `src/lib.velt`: the API (re-exports); `src/database.velt`, `statement.velt`, `transaction.velt`,
  `run_result.velt`, `errors.velt`: one type each; `src/sqlite3.velt`: SQLite's C functions, the only
  `declare c`s, with `src/connection.velt` (the handle and its gate), `src/book.velt` (its statement cache),
  `src/info.velt` (what the cache remembers of a statement), `src/compiled.velt` (a stepped statement
  as a `RowSource`) and `src/binder.velt` (a `ParamSink`).
- `src/engine/`: the SQLite engine in Velt ([docs/engine.md](docs/engine.md); the design is
  [sqlite-engine.md](../../docs/internals/design/sqlite-engine.md)).
- `native/`: SQLite's amalgamation, unchanged; to update it, replace both files with a release's,
  update the version and checksums in `package.velt`, and run `velt native headers`.
- `tests/`: `velt test` in this directory runs them (the repository runs it for every package,
  `crates/veltc/tests/packages.rs`).

The package uses only public std APIs: velt/db (`readRows`, `readRow`, `writeParams`),
velt/ffi, velt/encoding (`utf8ByteAt`, `utf8Length`), velt/fs.
