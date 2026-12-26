// Node twin of missing_as_error.velt.
class Store {
    err = null;
    ok() {
        return !this.err;
    }
}
function missing() {
    console.log("field", new Store().ok());
    const o = {
        data: 1,
        none: null,
        error: new Error("e")
    };
    const a = o.nothing;
    const b = o.none;
    const c = o.nothing;
    const d = o.error;
    console.log(a === undefined, b === null, c === undefined, d === o.error);
    console.log(a ? "failed" : "fine", b ? "failed" : "fine", d ? "failed" : "fine");
    const r = {
        data: 1
    };
    console.log(r.error ? "failed" : "fine");
    const n = null;
    done(n, 3);
    let last = "a";
    try {
        throw last;
    } catch (e) {
        last = null;
        const kept = last;
        console.log(kept ? "failed" : "fine", typeof e);
    }
}
function done(err, v) {
    console.log(err ? "failed" : "fine", v);
}
missing();
