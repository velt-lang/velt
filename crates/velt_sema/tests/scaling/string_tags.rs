//! Whether the program has a `[Symbol.toStringTag]` is asked of its syntax once, not at every call of a
//! `toString` (#6581).

use super::common::programs::load_src;
use super::{check_work, counted_work, serial};

/// `n` calls of `toString`, on numbers and on values held as `any` (`anys`), in a program that proxies
/// an object, for which std's own code that calls it is checked too.
fn texts(n: usize, anys: bool) -> String {
    let ty = if anys { "any" } else { "number" };
    let one = |i: usize| format!("function text{i}(x: {ty}) {{ return x.toString(); }}\n");
    let all: String = (0..n).map(one).collect();
    let used: String = (0..n).map(|i| format!("text{i}({i});\n")).collect();
    format!(
        "{all}const p: any = new Proxy({{ a: 1 }} as any, {{}});\nconsole.log(String(p.a), \"a\" in p);\n\
         {used}"
    )
}

/// It was looked for in the whole program at every such call, also of a number's and in std's code,
/// which don't need the answer. It is looked for once where live code of std makes the text of an
/// `any`, which asks a record for its tag (`lazy_std::live_roots` `string_tag_root`), and not at all in
/// a program that makes none.
#[test]
fn a_string_tag_is_looked_for_once_a_round() {
    let walks = || [check_work().tag_walks];
    let _serial = serial();
    let looks = |src: &str| counted_work(&load_src(src), &walks)[0];
    let numbers = texts(20, false);
    let (proxy, uses) = (numbers.find("const p"), numbers.find("text0(0)"));
    let no_any = [&numbers[..proxy.unwrap()], &numbers[uses.unwrap()..]].concat();
    assert_eq!(looks(&no_any), 0, "nothing makes the text of an `any`");
    let work = |n, anys| looks(&texts(n, anys));
    assert_eq!(work(5, false), 1, "the text of an `any` asks for it");
    assert_eq!(work(80, false), 1, "a number's `toString` asks for it");
    let (few, many) = (work(5, true), work(80, true));
    assert!(few > 0, "a call on an `any` doesn't ask");
    assert_eq!(few, many, "walks for 5 calls and for 80");
}
