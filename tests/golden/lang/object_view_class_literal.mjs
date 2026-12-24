const _q = {
    q: 1
};
_q.q;
class A {
    f = "a";
    g = 1;
}
const a = new A();
const v = a;
v.f = "b";
v.g = 2;
console.log(v.f, v.g, a.f, a.g);
