// Node twin of as_const_members_wide.velt: prints its .out.

const w = {
    t: "b",
    n: 2
};
function g(p) {
    p.n++;
    return p.t + p.n;
}
console.log(g(w), w.n);
const names = {
    a: "x",
    b: "y"
};
const list = [
    names.a,
    names.b
];
list.push("z");
console.log(list);
const q = {
    t: "b"
};
console.log(q, JSON.stringify(q));
