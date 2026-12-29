//! A read of an array brings a view's element up to date (std's `arrayViewSyncAt`), which runs a
//! proxy's trap where the original is one, and fails where the element isn't of the view's type. It may
//! throw at the types whose arrays may be views, as the read itself (lower/can_throw/array_views.rs),
//! and not at every type of a program where some accessor throws.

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

/// An element that isn't a number goes on as an error from where it is read, with no proxy too; no pass is
/// spent to find that out.
#[test]
fn a_view_is_read_with_an_error_where_no_proxy_is() {
    let src = SRC.replace("PROXY", "");
    assert!(throws(&src, "f32"));
    assert!(throws(&src, "string"));
    let (_, passes) = ignoring_errors_of("no function", || lower_src(&src));
    assert_eq!(passes, 0);
}

#[test]
fn a_view_that_may_be_a_proxys_throws() {
    let src = SRC.replace("PROXY", PROXY);
    assert!(throws(&src, "string"));
    // No `any` is converted to a `number[]`: the body for one, which others reach, isn't missed.
    let (_, passes) = ignoring_errors_of("no function", || lower_src(&src));
    assert_eq!(passes, 0);
}

/// A view's helper can't hand an error on: it stands in only where none goes on, never for a read of the
/// program's, whatever a proxy that is no list throws.
#[test]
fn a_read_whose_error_goes_on_uses_no_helper() {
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
