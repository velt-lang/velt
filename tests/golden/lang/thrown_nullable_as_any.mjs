// Node twin of thrown_nullable_as_any.velt.
function thrower(x) {
    throw x;
}
function caught(x) {
    try {
        thrower(x);
    } catch (e) {
        return e;
    }
    return new Error("nothing thrown");
}
function orNull(x) {
    try {
        thrower(x);
    } catch (e) {
        return e;
    }
    return null;
}
function orUndefined(x) {
    return x === undefined ? undefined : caught(x);
}
function show(what, u) {
    console.log(what, typeof u, u === "a");
}
function rest(...xs) {
    for (const x of xs){
        show("rest", x);
    }
}
class Box {
    e;
}
function main() {
    const u = orNull("a");
    show("or null", u);
    const v = orUndefined("a");
    show("or undefined", v);
    const m = new Map();
    m.set("k", caught("a"));
    show("get", m.get("k"));
    show("get none", m.get("z"));
    const xs = [
        caught("a")
    ];
    show("find", xs.find((x)=>true));
    show("at", xs.at(0));
    show("pop", xs.pop());
    show("pop none", xs.pop());
    const b = new Box();
    show("field none", b.e);
    b.e = caught("a");
    show("field", b.e);
    rest(orNull("a"), 5);
    const last = orNull("a");
    const o = {
        cause: last,
        inner: {
            last
        }
    };
    show("literal", o.cause);
    show("nested literal", o.inner.last);
    const made = { cause: orNull("a") };
    show("call in a literal", made.cause);
    const list = [
        last,
        1
    ];
    show("element", list[0]);
    show("cause", new Error("w", {
        cause: last
    }).cause);
    show("either", xs.length == 0 ? last : 5);
    show("or else", last ?? 5);
    const f = ()=>orNull("a");
    show("returned", f());
    show("undefined itself", orUndefined(undefined));
    const real = new TypeError("real");
    const same = orNull(real);
    console.log(same === real);
}
main();
