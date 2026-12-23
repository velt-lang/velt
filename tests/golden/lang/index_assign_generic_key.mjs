// An index assignment whose key is of a type parameter: reading such a key again counts as running
// code, so it is bound to a temporary first, once. The compiler bound it without end and ran out of
// stack (#5491's review).

function lists(r, k, n) {
    r[k] ||= [];
    r[k] ??= [];
    r[k].push(n);
    r[k] &&= r[k];
}
function counts(r, k) {
    r[k] ??= 0;
    r[k] += 1;
    r[k]++;
    r[k] &&= r[k] * 2;
    return r[k] ||= 7;
}
function groupBy(xs, key) {
    const out = {};
    for (const x of xs){
        const k = key(x);
        (out[k] ??= []).push(x);
        out[key(x)] ||= [];
    }
    return out;
}
function element(xs, i) {
    xs[i] ||= 5;
    xs[i] += 1;
    xs[i] &&= xs[i] + 1;
    return (xs[i] = 9) + (xs[i] ??= 1);
}
function field(o, k) {
    o[k] ||= 3;
    o[k] += 1;
    return o[k] ??= 9;
}
class Groups {
    items = {};
    nested = [
        {
            lists: {}
        }
    ];
    reads = 0;
    last;
    constructor(last){
        this.last = last;
    }
    get key() {
        this.reads++;
        return this.last;
    }
    add(k, v) {
        this.items[k] ??= [];
        this.items[this.key] ||= [];
        this.nested[0].lists[this.key] ||= [];
        this.nested[0].lists[k] ??= [];
        this.nested[0].lists[this.last].push(v);
        return this.items[k].push(v);
    }
}
const r = {};
lists(r, "a", 1);
lists(r, "a", 2);
lists(r, "b", 3);
console.log(JSON.stringify(r));
const c = {};
console.log(counts(c, "x"), counts(c, "x"), JSON.stringify(c));
console.log(JSON.stringify(groupBy([
    1,
    2,
    3,
    4
], (n)=>n % 2 === 0 ? "even" : "odd")));
const xs = [
    0,
    1
];
console.log(element(xs, 0), element(xs, 1), xs.join());
console.log(field({
    a: 0,
    b: 5
}, "a"), field({
    a: 0,
    b: 5
}, "b"));
const g = new Groups("k");
console.log(g.add("q", 1), g.add("q", 2), g.reads, JSON.stringify(g.items), JSON.stringify(g.nested));
