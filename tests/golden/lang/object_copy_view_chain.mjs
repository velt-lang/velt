const px = new Proxy({
    q: 1
}, {});
console.log(px.q);
function narrow(x) {
    return x;
}
function chain() {
    const first = {
        a: 1,
        b: 1,
        d: 3
    };
    const second = {
        a: 0,
        b: 8,
        d: 0
    };
    const other = first;
    const one = second;
    const two = one;
    const three = narrow(two);
    const four = three;
    four.a = 83;
    four.b = 32;
    console.log(JSON.stringify(four), Object.keys(four).join());
    three.a = 76;
    console.log(first.a, other.a, second.a, one.a, two.a, four.a, second.b, other === one);
}
chain();
function earlier() {
    const o = {
        e: 6,
        f: 8,
        g: 1
    };
    const x = o;
    const y = x;
    const z = y;
    const last = z;
    y.e = 35;
    console.log(o.e, x.e, y.e, z.e, last.e, last.f, last.g);
}
earlier();
