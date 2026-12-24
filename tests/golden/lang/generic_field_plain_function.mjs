// check: no leaks
// A class field whose type is a generic function, given a function that isn't generic as its
// initializer (#6474).
function rec(a) {
    return String(a);
}
function both(a, ...rest) {
    return a + ":" + rest.length;
}
class Holder {
    g = rec;
    many = both;
}
class Of {
    of = both;
    own = rec;
}
class Low extends Of {
    low = rec;
}
const h = new Holder();
console.log(h.g(2), h.g("a"), h.many(1, 2));
const o = new Of();
console.log(o.of("x", 2), o.of(true, 3), o.own(4));
const l = new Low();
console.log(l.low(5), l.of(6, "s"), l.own("t"));
const f = h.g;
console.log([1, 2].map((n) => f(n)).join());
