class G {
    v = "a";
    static made = 0;
    up(x) {
        return this.v + x;
    }
    get f() {
        return (n)=>n + this.v;
    }
}
const x = new G();
console.log(x["up"]("c"), x["f"](2), x?.["up"]("d"));
const o = {
    "a-b": (n)=>n * 2,
    n: 1,
    inner: {
        go: (s)=>s + "!"
    }
};
console.log(o["a-b"](4), o.inner["go"]("x"));
try {
    o["missing"](1);
} catch (e) {
    console.log(e.message);
}
const s = "abc";
console.log(s["toUpperCase"](), s["slice"](1));
const xs = [
    1,
    2
];
xs["push"](5);
console.log(xs, xs["map"]((v)=>v * 2));
const fs = [
    (n)=>n + 1,
    (n)=>n * 10
];
const holder = {
    fs,
    "7": (n)=>-n
};
console.log(fs["1"](3), holder.fs["0"](3), holder["7"](4));
