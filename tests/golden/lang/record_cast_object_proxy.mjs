class Box {
    r;
    o;
    constructor(r) {
        this.r = r;
        this.o = r;
    }
    put(k, v) {
        this.r[k] = v;
    }
}
const traps = new Proxy({ a: "own" }, {
    get(t, k) {
        return "trap " + String(k) + " " + t["a"];
    },
});
const boxed = new Box(traps);
boxed.put("a", "set");
console.log(boxed.o.a, boxed.o.b);
const own = new Box({ a: "one" });
own.put("a", "two");
console.log(own.o.a, own.o.b);
export {};
