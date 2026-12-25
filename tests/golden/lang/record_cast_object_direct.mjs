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
const box = new Box({ a: "one" });
console.log(box.o.a, box.o.b);
box.put("a", "tw" + "o");
box.put("b", "three".toUpperCase());
console.log(box.o.a + box.o.b, box.o.a.length);
delete box.r["b"];
console.log(box.o.a, box.o.b);
const mixed = { a: 1, b: "x" };
const m = mixed;
mixed["a"] = "now";
console.log(m.a, m.b);
mixed["b"] = 7;
console.log(m.a, m.b);
export {};
