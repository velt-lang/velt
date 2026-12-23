class B {
    k = 1;
    name = "b";
}
class G extends B {
    v;
    constructor(v){
        super(), this.v = v;
    }
    get twice() {
        return [
            this.v,
            this.v
        ];
    }
    hi() {
        return `hi ${this.v}`;
    }
    set(v) {
        this.v = v;
    }
}
class H extends G {
    w = "w";
}
class N extends H {
    z = 9;
}
const g = new G(2);
const h = new H("hs");
const n = new N(true);
const all = [
    new B(),
    g,
    h,
    n,
    new G("gs")
];
for (const b of all){
    const x = b;
    console.log(x.k, x.v, x.w, x.z, x.twice);
    console.log("v" in x, "w" in x, Object.keys(x).join());
    console.log(JSON.stringify(x), x);
    console.log(x instanceof G, x instanceof H, x instanceof N, x instanceof B);
    if ("v" in x) {
        console.log(x.hi());
    }
    console.log(Object.entries(x).length);
}
const xg = all[1];
xg.v = 10;
xg.set(xg.v + 1);
console.log(g.v, xg === g);
const back = xg;
console.log(back.v, back === g);
const hx = all[2];
console.log(hx.v, hx.w);
const h2 = h;
console.log(h2.v);
const u = all[4];
console.log(u.v);
