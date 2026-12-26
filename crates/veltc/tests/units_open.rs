//! What std's unit settles before there is a program and no program is asked about: whether a `const`
//! bound to a part of an object may stay a borrow while the statements after it call something
//! (velt_sema `ownership::exclusive::let_borrow`). A call that replaces what the part is in would
//! leave it pointing at freed memory. With `VELT_UNITS_OPEN` the check that makes a unit decides each
//! body a second time as if every such call did, and names the functions whose answer changes. Each of
//! std's is here with why no program's code can do that.

mod no_window;
mod test_dir;

use std::path::Path;

const PRIVATE: &str =
    "in a private field that only std's code replaces, and what is called in between is private too";
const INTERNAL: &str =
    "the class is internal: a program neither has one nor extends it, and nothing given by it runs";
const REGEX: &str = "the regular expression engine: it runs no code but its own over a string";

const KNOWN: &[(&str, &str)] = &[
    (
        "std/collections/btree/batch::descendMany",
        "`batchWindows` is made once with the pool and only written into",
    ),
    (
        "std/collections/btree/pool::Pool.innerSlot",
        "the program's `compareTo` gets the key and may change the map: the key stays what it was \
         (tests/golden/std/btree_map_compare_changes)",
    ),
    (
        "std/collections/btree_map::BTreeMap.forEach",
        "the callback is a function value, which counts as doing anything; the rest are calls of the pool, \
         which is internal",
    ),
    (
        "std/collections/concurrent/split::insertSeparator",
        "reads strings and numbers of the map by std's own functions",
    ),
    ("std/compress/inflate/inflate_decoder::InflateDecoder.head", PRIVATE),
    ("std/compress/inflate/inflate_decoder::InflateDecoder.trail", PRIVATE),
    ("std/generate/serve::serve", INTERNAL),
    ("std/gpu/uniform_array::misplaced", "calls itself and methods of strings"),
    (
        "std/lang/hooks/inspect_layout_parse::entry",
        "lays out text that is already made",
    ),
    ("std/lang/map/order::mapSegmentAt", "searches numbers"),
    ("std/lang/proxy::Proxy.#plain", PRIVATE),
    ("std/lang/this_fn::ThisFn.Symbol(thisFnHash)", INTERNAL),
    ("std/net/http/fetch/client/conn::Conn.write", INTERNAL),
    ("std/net/http/fetch/request::Request.hasBody", PRIVATE),
    ("std/net/http/fetch/tee::Tee.take", INTERNAL),
    ("std/net/tls/x509/certificate::readTime", INTERNAL),
    ("std/net/tls/x509/der::DerReader.header", INTERNAL),
    ("std/net/tls/x509/extensions::keyUsageBits", INTERNAL),
    ("std/net/tls/x509/path::PathBuilder.build", INTERNAL),
    (
        "std/prelude/errors::Error.stack",
        "`extras` is not used after `name` and `message`, which a subclass may override",
    ),
    ("std/text/regex/backtrack::backtrack", REGEX),
    ("std/text/regex/compiler::Compiler.numberJoins", REGEX),
    ("std/text/regex/compiler::Compiler.set", REGEX),
    ("std/text/regex/compiler::Compiler.setIndex", REGEX),
    ("std/text/regex/dfa::Dfa.step", REGEX),
    ("std/text/regex/find::backRun", REGEX),
    ("std/text/regex/find::startsOf", REGEX),
    ("std/text/regex/hints::hint", REGEX),
    ("std/text/regex/literals::Literals.visit", REGEX),
    ("std/text/regex/pike::add", REGEX),
    ("std/text/regex/pike::pike", REGEX),
    ("std/text/regex/prefilter::wide", REGEX),
    ("std/text/regex/quick::quick", REGEX),
    ("std/text/regex/regexp::RegExp.execAt", PRIVATE),
    ("std/text/regex/regexp::RegExp.execStuck", PRIVATE),
    ("std/text/regex/regexp::RegExp.matchAll", PRIVATE),
    ("std/text/regex/regexp::RegExp.matches", PRIVATE),
    ("std/text/regex/regexp::RegExp.test", PRIVATE),
    ("std/text/regex/wide_avx2::wide32", REGEX),
];

/// The functions a check that makes a unit names, in the order of their names.
fn open(dir: &Path, packages: &str) -> Vec<String> {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "main.velt"])
        .current_dir(dir.join("app"))
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .env("VELT_UNITS", "2")
        .env("VELT_UNITS_PACKAGES", packages)
        .env("VELT_UNITS_DISK", dir.join(format!("units-{packages}")))
        .env("VELT_UNITS_MAKE", "1")
        .env("VELT_UNITS_SAY", "1")
        .env("VELT_UNITS_OPEN", "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}");
    let mut names: Vec<String> = (said.lines())
        .filter_map(|l| l.strip_prefix("velt-units: open ")?.split_once(' '))
        // The mark before a symbol's name (`[thisFnHash]`).
        .map(|(_, name)| name.replace('\u{ffff}', ""))
        .collect();
    names.sort();
    names.dedup();
    names
}

#[test]
fn no_program_s_code_runs_while_std_borrows_what_it_could_replace() {
    let dir = test_dir::TestDir::new();
    let dir = dir.path();
    let put = |path: &str, text: &str| {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let manifest = |rest: &str| {
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ version: \"0.1.0\", {rest} }};\n")
    };
    let lib = include_str!("units_packages_programs/open/lib.velt");
    put("lib/package.velt", &manifest("name: \"lib\""));
    put("lib/src/lib.velt", lib);
    put(
        "app/package.velt",
        &manifest("name: \"app\", dependencies: { lib: { path: \"../lib\" } }"),
    );
    put(
        "app/main.velt",
        "import { shown } from \"lib\";\nconsole.log(shown());\n",
    );
    // The package's function whose element a program's method can free is one.
    let with = open(dir, "all");
    assert!(with.iter().any(|n| n.ends_with("first")), "{with:?}");

    let std = open(dir, "0");
    let known: Vec<&str> = KNOWN.iter().map(|k| k.0).collect();
    let new: Vec<&String> = std
        .iter()
        .filter(|n| !known.contains(&n.as_str()))
        .collect();
    assert!(
        new.is_empty(),
        "std binds a `const` to a part of an object there and calls something before the last use of it. \
         Look whether a program's code can run in between (a callback, a method it overrides or \
         implements, a `toString`) and replace what the part is in. If it can, take the value before the \
         call; if not, add the function here with the reason: {new:?}"
    );
    // `wide_avx2` is there on x86-64 alone.
    let here = |name: &str| cfg!(target_arch = "x86_64") || !name.contains("avx2");
    let gone: Vec<&&str> = (known.iter())
        .filter(|k| here(k) && !std.iter().any(|n| n == **k))
        .collect();
    assert!(
        gone.is_empty(),
        "named here, but no longer so in std: {gone:?}"
    );
}
