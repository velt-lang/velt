var E = /*#__PURE__*/ function(E) {
    E[E["A"] = 0] = "A";
    E[E["B"] = 1] = "B";
    return E;
}(E || {});
const o = {
    f: 0,
    g: 1,
    h: 0
};
console.log(o.f);
const v = o;
v.f = 1;
console.log(o.f, v.f);
