// The Node twin of tests/golden/lang/boxed_generic_fn_widened.velt; its .out is what Node 22 prints.
function box(x) {
    return x;
}
class Cell {
    v;
    constructor(v) {
        this.v = v;
    }
    out() {
        return { list: [this.v] };
    }
}
function keep(x) {
    return x;
}
const a = box(() => 9);
const f = a;
const g = f;
console.log(g(5));
const b = new Cell(() => "cell").out().list[0];
const h = b;
const k = h;
console.log(k("given"));
const own = keep((x) => x ?? 1);
console.log(own(), own(2), box(3) + box(4));
const all = new Map([["own", own]]);
console.log(all.get("own")(7), [own].map((o) => o(8)).join());
