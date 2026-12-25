// Node twin of tests/golden/lang/record_symbols_one_description.velt.
const TAG = Symbol("tag");
const SAME = Symbol("tag");
const both = {
    [TAG]: 1,
    [SAME]: 2
};
console.log(both[TAG], both[SAME]);
function pick(o, k) {
    const r = {};
    r[k] = o[k];
    return r;
}
const proxy = new Proxy({
    x: 1
}, {});
console.log(proxy.x, pick({
    x: 2,
    y: 3
}, "x"));
const record = {
    type: "b",
    next: null
};
record[TAG] = 3;
record[SAME] = 4;
const a = record;
const node = a;
const n = node;
console.log(n[TAG], n[SAME], TAG in n, SAME in n);
const copy = {
    ...n
};
console.log(copy[TAG], copy[SAME]);
