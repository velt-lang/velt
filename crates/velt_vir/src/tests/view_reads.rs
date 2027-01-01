//! A read of an array brings a view's element up to date (std's `arrayViewSyncAt`), which runs a
//! proxy's trap where the original is one, and finds one that isn't of the type. It may throw at the
//! types whose arrays may be views, as the read itself (lower/can_throw/array_views.rs).

use super::*;
use crate::lower::ignoring_errors_of;

/// Arrays an `any` is converted to, and an accessor that throws, read through a view of its object.
const SRC: &str = "class Late { get n(): number { if (Math.random() < 2) { throw new RangeError(\"late\"); } return 1; } }
interface HasN { n: number }
const held: any = { nums: [1, 2, 3], texts: [\"a\"], late: new Late() };
function nums(xs: f32[], i: i32): f32 { return xs[i] + xs[i + 1]; }
function texts(xs: string[]): string { return xs[0]; }
console.log(nums(held.nums as f32[], 0), texts(held.texts as string[]));
try { console.log((held.late as HasN).n); } catch (e) { console.log((e as Error).message); }
PROXY";

const PROXY: &str = "const raw = (): any => new Proxy([\"x\"], { get(o: any, k: any): any { if (k === \"0\") { throw new RangeError(\"trap\"); } return o[k]; } });
try { console.log(texts(raw() as string[])); } catch (e) { console.log((e as Error).message); }
";

/// Do the instances of `arrayViewSyncAt` for `of` throw in the program of `src`?
fn throws(src: &str, of: &str) -> bool {
    let v = lower_src(src);
    let made = |f: &&vir::Function| {
        f.symbol.contains("arrayViewSyncAt") && f.symbol.ends_with(of) && !f.blocks.is_empty()
    };
    let names = || {
        (v.funcs.iter())
            .filter(|f| f.symbol.contains("arrayView"))
            .map(|f| &f.symbol)
    };
    let f = v.funcs.iter().find(made);
    let f = f.unwrap_or_else(|| panic!("none of {of}: {:?}", names().collect::<Vec<_>>()));
    // One that may throw has a place for its result.
    f.params.len() > 2
}

#[test]
fn a_view_may_throw_where_no_proxy_is() {
    let src = SRC.replace("PROXY", "");
    assert!(throws(&src, "f32"));
    assert!(throws(&src, "string"));
}

#[test]
fn a_view_that_may_be_a_proxys_throws() {
    let src = SRC.replace("PROXY", PROXY);
    assert!(throws(&src, "string"));
    // No `any` is converted to a `number[]`: the body for one, which others reach, isn't missed.
    let (_, passes) = ignoring_errors_of("no function", || lower_src(&src));
    assert_eq!(passes, 0);
}

/// A view's helper can't hand an error on, so it doesn't stand in for a hook that may throw, with a proxy
/// in the program or without.
#[test]
fn the_helper_of_a_view_stands_in_for_nothing_that_throws() {
    let nums = |proxy: &str| {
        let v = lower_src(&SRC.replace("PROXY", proxy));
        let f = v.funcs.iter().find(|f| f.symbol.ends_with("_V4nums"));
        let of = |c: &&String| c.starts_with("_Gview");
        super::frozen_uncaught::calls(&v, f.expect("no `nums`"))
            .iter()
            .filter(of)
            .count()
    };
    let object = "const o: any = new Proxy({ a: 1 }, { get(o: any, k: any): any { throw new RangeError(\"trap\"); } });
try { console.log(o.a); } catch (e) { console.log((e as Error).message); }
";
    for proxy in ["", object, PROXY] {
        assert_eq!(nums(proxy), 0, "{proxy}");
    }
}

/// An `any` holds no view, only a proxy the program made: a read of one asks for the proxy's `get` nowhere
/// else, though a read of a view may throw.
#[test]
fn a_read_of_an_any_asks_for_a_proxy_only_where_the_program_makes_one() {
    let src = |more: &str| {
        let reads = "function read(o: any): any { return o.late; }\nfunction asks(o: any): boolean { return \"late\" in o; }\ntry { console.log(read(held) === null, asks(held)); } catch (e) { console.log((e as Error).message); }\n";
        SRC.replace("PROXY", "") + reads + more
    };
    let asked = |more: &str| {
        let v = lower_src(&src(more));
        let of = |name: &str| {
            let f = v.funcs.iter().find(|f| f.symbol.ends_with(name));
            let calls = super::frozen_uncaught::calls(&v, f.expect("the function"));
            calls.iter().filter(|c| c.contains("proxy")).count()
        };
        (of("_V4read"), of("_V4asks"))
    };
    assert_eq!(asked(""), (0, 0));
    let (read, asks) = asked(PROXY);
    assert!(read > 0 && asks > 0, "{read} {asks}");
}
