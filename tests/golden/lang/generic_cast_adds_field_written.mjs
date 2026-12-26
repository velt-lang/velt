// The Node twin of generic_cast_adds_field_written.velt.
function both(a, b) {
    return a;
}
const o = {
    n: 1
};
const r = both(o, {});
r.n = 5;
r.tag = "x";
console.log(o.n, r.n, r.tag);
console.log(o, "tag" in o);
