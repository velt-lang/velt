class G {
    v = "a";
    up(x) {
        return this.v + x;
    }
}
const x = new G();
const px = new Proxy(x, {});
console.log(px.v, x["up"]("c"));
const fp = new Proxy({
    go (n) {
        return n + 1;
    }
}, {
    get (t, k) {
        return k === "own" ? (n)=>n * 10 : t[k];
    }
});
console.log(fp["go"](1), fp["own"](2));
