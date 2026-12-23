var E = /*#__PURE__*/ function(E) {
    E[E["A"] = 1] = "A";
    E[E["B"] = 2] = "B";
    return E;
}(E || {});
var S = /*#__PURE__*/ function(S) {
    S["X"] = "x";
    S["Y"] = "y";
    return S;
}(S || {});
class A {
    g = 1;
    e = 1;
    s = "x";
    o;
    n = null;
}
const a = new A();
const v = a;
v.g = 2;
v.e = 2;
v.s = "y";
v.n = 1;
console.log(a.g, a.e, v.e, a.s, v.s === "y", a.n, v.e === 2);
const o = {
    f: 1,
    g: 1,
    h: 0,
    e: 2
};
const w = o;
console.log(w.g, w.f, w.e);
o.f = "t";
console.log(w.f);
w.e = 1;
w.f = 2;
console.log(o.e, o.f, w.f === 2);
switch(w.e){
    case 1:
        console.log("A");
        break;
    case 2:
        console.log("B");
        break;
}
console.log(w.e, JSON.stringify(w));
function f(x) {
    x.e = 2;
    return x.e;
}
console.log(f(o), o.e);
