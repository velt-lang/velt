class T {
    n = 0;
    h = [];
    r = {};
    m = new Map();
    one = null;
    log = [];
    constructor(k) {
        this.h.push((d) => {
            this.n += d;
        });
        this.r[k] = (d) => {
            this.n += d;
            this.log.push(k + d);
        };
        this.m.set(k, (d) => {
            this.n -= d;
        });
    }
    more(k) {
        this.h.push((d) => {
            this.n += d;
        }, (d) => {
            this.log.push("m" + d);
        });
        this.r["x" + k] = (d) => {
            this.r["y"] = (e) => {
                this.n += e + d;
            };
        };
        this.m
            .set("x", (d) => {
            this.m.delete("x");
            this.n += d;
        })
            .set("z", (d) => {
            this.n = d;
        });
        this.h[0] = (d) => {
            this.h = [];
            this.n += 1000 * d;
        };
        return this;
    }
    selfish() {
        return this.h.push((d) => {
            this.h.push((e) => {
                this.n += e + d;
            });
        }) +
            this.n;
    }
}
const t = new T("a");
t.more("b").selfish();
for (const f of [...t.h]) {
    f(1);
}
console.log(t.n, t.h.length, t.log);
t.h.push((d) => {
    t.n += d;
});
for (const f of [...t.h]) {
    f(2);
}
t.r["a"](3);
t.r["xb"](4);
t.r["y"](5);
t.m.get("a")(6);
t.m.get("x")(7);
console.log(t.n, t.m.size, Object.keys(t.r), t.log);
t.m.get("z")(8);
console.log(t.n);
function run(hs, f) {
    hs.push(f);
    for (const h of [...hs]) {
        h(1);
    }
}
const hs = [];
const box = [0];
run(hs, (d) => {
    box.push(d);
});
console.log(box, hs.length);
const w = new WeakMap();
const key = {};
class K {
    c = 0;
    w = new WeakMap();
    q = [[]];
    go() {
        this.w.set(key, (d) => {
            this.c += d;
        });
        this.q[0].push((d) => {
            this.c += d;
        });
    }
}
const k = new K();
k.go();
k.w.get(key)(3);
for (const f of k.q[0]) {
    f(10);
}
console.log(k.c);
class Bus2 {
    n = 0;
    subs = [];
    set = new Set();
    constructor() {
        this.subs.push(() => {
            this.n++;
        });
        this.subs.unshift(() => {
            this.n += 2;
        });
        this.set.add(() => {
            this.n += 4;
        });
    }
    grow() {
        this.subs.push(() => {
            this.subs.push(() => {
                this.n = 0;
            });
        });
    }
    fire() {
        const now = this.subs.length;
        for (let i = 0; i < now; i++) {
            this.subs[i]();
        }
        for (const s of this.set) {
            s();
        }
        return this.n;
    }
}
const b2 = new Bus2();
console.log(b2.fire());
b2.grow();
console.log(b2.fire(), b2.subs.length, b2.fire(), b2.subs.length);
function turns(hooks) {
    hooks.push(() => {
        hooks.pop();
        return 5;
    });
}
const turnList = [() => 1];
turns(turnList);
console.log(turnList[1](), turnList.length);
