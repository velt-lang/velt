class A {
    f = "a";
    n = 1;
    g = 1;
}
function main() {
    const o = {
        f: "a",
        on: true,
        g: 1,
        h: 0
    };
    const v = o;
    v.f = "b";
    v.on = "x";
    console.log(o.f, v.f, o.on, v.on);
    o.f = "a";
    v.g = 5;
    console.log(v.f, o.g);
    const a = new A();
    const w = a;
    w.f = "b";
    w.n = 2;
    w.g = 2;
    console.log(a.f, a.n, a.g, w.f);
    a.f = "a";
    console.log(w.f);
    const r = {
        k: "a",
        n: 1,
        h: 0
    };
    const s = r;
    s.k = "b";
    s.n = 4;
    console.log(r.k, r.n, s.k);
}
main();
