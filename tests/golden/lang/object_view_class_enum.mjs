const _q = {
    q: 1
};
_q.q;
var E = /*#__PURE__*/ function(E) {
    E[E["A"] = 1] = "A";
    E[E["B"] = 2] = "B";
    return E;
}(E || {});
class A {
    g = 1;
    e = 1;
}
const a = new A();
const v = a;
v.g = 2;
v.e = 2;
console.log(a.g, a.e, v.e);
