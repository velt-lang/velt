function getter(n) {
    return {
        get v () {
            return n;
        },
        m () {
            return this.v;
        }
    };
}
function field(n) {
    return {
        v: n,
        m () {
            this.v++;
            return this.v;
        }
    };
}
const g = getter(3);
console.log(g.v, g.m());
const held = field(5);
const f = held;
console.log(f.m(), f.v, f.m(), held.v);
function chain() {
    const xs = [];
    return {
        get items () {
            return xs.join(",");
        },
        add (x) {
            xs.push(x);
            return this;
        },
        each (f) {
            const self = this;
            return self.items.split(",").map((x)=>f(x));
        },
        total (by) {
            return xs.map((x)=>by(x) + (this.items.length > 0 ? 1 : 0)).reduce((a, b)=>a + b, 0);
        }
    };
}
const c = chain();
console.log(c.add("a").add("bc").items, c.add("d") === c);
console.log(c.each((x)=>x.length).join(" "), c.each((x)=>x + "!").join(" "), c.total((x)=>x.length));
