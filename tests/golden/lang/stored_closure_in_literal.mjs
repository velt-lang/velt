// A closure in a value that is stored in the object's own field (an object literal, either side of
// `b ? … : …`, a spread array) may change the object, as one that is stored itself may (#5850).
class Literals {
    n = 0;
    x = [];
    y = [];
    m = new Map();
    r = {};
    o = { hs: [] };
    add() {
        this.x.push({
            f: () => {
                this.n++;
            },
        });
    }
    set() {
        this.m.set("a", {
            f: () => {
                this.n += 10;
            },
        });
        this.r["b"] = {
            f: () => {
                this.n += 100;
            },
        };
        this.o.hs.push({
            f: () => {
                this.o = { hs: [] };
                this.n += 1000;
            },
        });
    }
    un() {
        this.x.unshift({
            f: () => {
                this.x = [];
                this.n += 10000;
            },
        });
    }
}
const lits = new Literals();
lits.add();
lits.set();
lits.un();
for (const f of lits.x) {
    f.f();
}
lits.m.get("a").f();
lits.r["b"].f();
lits.o.hs[0].f();
console.log(lits.n, lits.x.length, lits.o.hs.length);
class Choice {
    n = 0;
    y = [];
    either(b) {
        this.y.push(b
            ? () => {
                this.n++;
            }
            : () => {
                this.n += 5;
            });
    }
    spread() {
        this.y.push(...[
            () => {
                this.n += 7;
            },
        ]);
    }
}
const c = new Choice();
c.either(true);
c.either(false);
c.spread();
for (const f of c.y) {
    f();
}
console.log(c.n);
// The closure runs before the array is pushed to: the push goes to the array read first.
class Early {
    n = 0;
    x = [];
    run(o) {
        o.f();
        return o;
    }
    reset() {
        this.x = [];
        this.n += 3;
    }
    go() {
        this.x.push(((f) => {
            f();
            return { f: () => f() };
        })(() => {
            this.reset();
        }));
    }
}
const early = new Early();
early.go();
for (const f of early.x) {
    f.f();
}
console.log(early.n, early.x.length);
class Nested {
    n = 0;
    x = [];
    add() {
        this.x.push({
            f: () => {
                this.x.push({
                    f: () => {
                        this.n++;
                    },
                    k: this.x.length,
                });
                this.n += 10;
            },
            k: this.x.length,
        });
    }
}
const nest = new Nested();
nest.add();
nest.x[0].f();
nest.x[1].f();
console.log(nest.n, nest.x.map((e) => e.k).join());
const xs = [];
xs.push(() => xs.length);
xs.push(...[() => xs.push(() => 1)]);
console.log(xs[1](), xs[0]());
const os = [];
os.push({
    f: () => {
        os.push({ f: () => 0 });
        return os.length;
    },
});
console.log(os[0].f(), os.length);
let ys = [];
ys.push({
    f: () => {
        ys = [];
        return ys.length;
    },
});
console.log(ys[0].f(), ys.length);
function add(a, log) {
    a.push({
        f: () => {
            a.pop();
            log.push("x");
        },
    });
}
const a = [];
const log = [];
add(a, log);
add(a, log);
a[0].f();
console.log(a.length, log);
class T {
    roots = [];
    seen = 0;
    add(name) {
        this.roots.push({
            name,
            kids: [],
            on: () => {
                this.seen++;
                return name + this.roots.length;
            },
        });
    }
    deep() {
        this.roots.push({
            name: "d",
            kids: [{ name: "e", kids: [], on: () => "e" + ++this.seen }],
            on: () => {
                this.roots.splice(0, 1);
                return "d" + this.roots.length;
            },
        });
    }
}
for (let i = 0; i < 50; i++) {
    const t = new T();
    t.add("a");
    t.add("b");
    t.deep();
    const l = [...t.roots];
    if (i === 49) {
        console.log(l.map((r) => r.on()).join(), l[2].kids[0].on(), t.roots.length, t.seen);
    }
}
// The closure copies the array it is in, and others of the object.
class Copies {
    v = "";
    n = 0;
    fs = [];
    os = [{ a: 1 }];
    ns = [[1]];
    on() {
        this.fs.push((x) => {
            this.v = x;
            const k = [...this.fs];
            this.n += k.length;
        });
        this.fs.push((x) => {
            const first = this.fs[0];
            this.fs = [first];
            for (const g of this.fs) {
                if (g !== first) {
                    this.n = -1;
                }
            }
            const os = [...this.os, { a: 5 }];
            os[0].a++;
            const ns = [...this.ns];
            ns[0].push(3);
            this.n += os.length + this.os[0].a + this.ns[0].length;
        });
    }
}
const copies = new Copies();
copies.on();
for (const f of [...copies.fs]) {
    f("x");
}
console.log(copies.n, copies.v, copies.fs.length, copies.os, copies.ns);
