// Node twin of tests/golden/lang/moved_elements_types.velt.
class Box {
    s;
    constructor(s){
        this.s = s;
    }
}
function put(q) {
    q[0] = new Box("new");
}
const mk = ()=>[
        new Box("old"),
        null
    ];
function twice(xs) {
    if (xs[0] !== null) {
        put(xs);
        const b = xs[0];
        const t = [
            b,
            b
        ];
        console.log(t[0].s, t.length);
        const u = [
            b,
            new Box("z")
        ];
        console.log(u[0].s, u[1].s);
        const w = [
            new Box("y"),
            b
        ];
        console.log(w[1].s.length);
    }
}
function chain(xs) {
    if (xs[0] !== null) {
        put(xs);
        const b = xs[0];
        const k = b?.s.length;
        console.log(k, k + 1);
        const m = b?.s.length;
        console.log(m + 1);
        const s = b?.s;
        console.log(s.toUpperCase(), b?.s, b?.s.length);
        console.log(b?.s.length > 2, b?.s === "new");
        if (b?.s) {
            console.log("t");
        }
    }
}
function text(xs) {
    if (xs[0] !== null) {
        xs.reverse();
        const b = xs[0];
        console.log(b?.length, [
            b,
            b
        ], {
            b
        });
        console.log(`${b?.length}`);
        console.log(b?.length ?? "none");
        if (b?.length === undefined) {
            console.log("undef");
        }
        if (!b?.length) {
            console.log("no length");
        }
    }
}
twice(mk());
chain(mk());
text([
    "abc",
    null
]);
text([
    "abc",
    "de"
]);
