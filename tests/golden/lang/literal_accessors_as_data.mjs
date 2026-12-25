// Node twin of literal_accessors_as_data.velt.
function own() {
    const outer = {
        request: "outer",
        get who () {
            return this.request;
        }
    };
    console.log(outer.who);
    outer.request = "x";
    console.log(outer.who, Object.keys(outer).join(), JSON.stringify(outer));
    const c2 = {
        ...outer
    };
    outer.request = "y";
    console.log(c2.who, outer.who, outer === outer);
    console.log(outer);
}
function alias() {
    let n = 1;
    const p = {
        get a () {
            return n;
        },
        set a (v){
            n = v;
        },
        get b () {
            return "b" + n;
        }
    };
    p.a = 4;
    p.a += 2;
    console.log(n, p.a, p.b);
    function f(q) {
        return q.a + q.b;
    }
    console.log(f(p));
    const { a, b } = p;
    console.log(a, b);
    const xs = [
        p,
        {
            a: 9,
            b: "plain"
        }
    ];
    n = 8;
    console.log(xs.map((x1)=>x1.a + x1.b).join());
}
function optional() {
    function mk(r) {
        return {
            request: r,
            get who () {
                return this.request + "!";
            }
        };
    }
    const x1 = mk("q");
    console.log(x1.who);
    x1.request = "z";
    console.log(x1.who);
    const o = {
        get a () {
            return 3;
        }
    };
    console.log(o.a, o.b, Object.keys(o).join());
    let k = 0;
    const w = {
        set b (v){
            k++;
        }
    };
    w.b = "s";
    console.log(k, w.b);
}
function looks() {
    let k = 1;
    const o = {
        get a () {
            return k;
        },
        set a (v){
            k = v;
        },
        get b () {
            return "b" + this.a;
        }
    };
    for(const x1 in o){
        console.log(x1);
    }
    console.log("b" in o, "c" in o, o.c);
    o.a++;
    o.a += 5;
    console.log(k, o.b);
    const t = o;
    t.a = 1;
    console.log(o.a, t === o);
    const s = {
        ...o
    };
    k = 50;
    console.log(s.a, s.b, o.b);
    const { a, ...rest } = o;
    console.log(a, JSON.stringify(rest));
    console.log(o);
    const copy = structuredClone({
        ...o
    });
    console.log(copy.a);
    const xs = [
        o
    ];
    xs[0].a = 3;
    console.log(k, xs.includes(o));
    const m = new Map([
        [
            "k",
            o
        ]
    ]);
    m.get("k").a = 4;
    console.log(k);
    function f({ a: q }) {
        return q;
    }
    console.log(f(o));
    console.log(o.a > 3 ? o.b : "-");
}
function generic() {
    function box(v1, f) {
        let cur = v1;
        return {
            get value () {
                return cur;
            },
            set value (x){
                cur = x;
            },
            get len () {
                return f(cur);
            }
        };
    }
    const a = box("abc", (s)=>s.length);
    const b = box(5, (n)=>n);
    a.value = "hello";
    b.value += 2;
    console.log(a.value, a.len, b.value, b.len);
    const c = box([
        1
    ], (x1)=>x1.length);
    c.value.push(2);
    console.log(c.len);
}
function parts() {
    const st = {
        x: 1
    };
    const l = [
        1
    ];
    const p = {
        get a () {
            return l.length;
        },
        get list () {
            return l;
        },
        get o () {
            return st;
        }
    };
    p.list.push(2);
    p.o.x = 9;
    console.log(p.a, l.join(), st.x, p.o === st, p.list === l);
    const d = p.o;
    d.x++;
    console.log(st.x);
    const f = (q)=>q.a;
    console.log(f(p));
    let r = p;
    r = {
        a: 1,
        list: [],
        o: {
            x: 0
        }
    };
    console.log(r.a, p.a);
}
async function mk(n) {
    let k = n;
    await null;
    return {
        get a () {
            return k;
        },
        set a (v){
            k = v;
        },
        get b () {
            return "b" + k;
        }
    };
}
async function main() {
    const c = await mk(2);
    c.a = 9;
    console.log(c.a, c.b);
    const all = await Promise.all([
        mk(1),
        mk(2)
    ]);
    all[0].a = 7;
    console.log(all.map((x1)=>x1.b).join());
    const u = Math.random() > 2 ? null : c;
    console.log(u?.b, u.a);
    function* g() {
        yield c;
    }
    for (const x1 of g()){
        x1.a = 1;
    }
    console.log(c.a);
    const arr = [
        {
            get a () {
                return 1;
            },
            b: "p"
        },
        {
            a: 2,
            b: "q"
        }
    ];
    console.log(arr.map((x1)=>x1.a + x1.b).join(), arr.find((x1)=>x1.b === "q")?.a);
    const nest = {
        c: {
            get a () {
                return 5;
            },
            get b () {
                return "n";
            }
        }
    };
    console.log(nest.c.a, nest.d?.a, JSON.stringify(nest));
}
function self() {
    function look(c) {
        return c.b + c.a;
    }
    let k = 1;
    const o = {
        get a () {
            return k;
        },
        set a (v){
            k = v;
        },
        get b () {
            return "b";
        },
        get me () {
            return this;
        }
    };
    console.log(look(o.me), o.me === o);
    o.me.a = 5;
    console.log(k, o.me.me.a);
    const all = [];
    function reg(p) {
        all.push(p);
        return "r" + p.n;
    }
    const q = {
        n: 1,
        get s () {
            return reg(this);
        }
    };
    console.log(q.s, all[0] === q);
    all[0].n = 7;
    console.log(q.n, q.s);
    const r = {
        n: 2,
        get s () {
            const self = this;
            const f = ()=>self.n;
            self.n++;
            return "x" + f();
        }
    };
    console.log(r.s, r.n);
    all.length = 0;
}
own();
self();
alias();
optional();
looks();
generic();
parts();
main();
