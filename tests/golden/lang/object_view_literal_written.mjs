function main() {
    const o = {
        f: "a",
        g: 1,
        h: 0
    };
    const v = o;
    const b = "b";
    v.f = b;
    console.log(v.f, o.f);
    const q = "x";
    const w = {
        only: q,
        g: 1,
        h: 0
    };
    w.only = q;
    console.log(w.only);
    const r = {
        k: "a",
        n: 1,
        h: 0
    };
    const s = r;
    s.n = 4;
    console.log(s.k, r.k, r.n);
}
main();
