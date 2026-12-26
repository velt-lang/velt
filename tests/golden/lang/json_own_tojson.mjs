class Base {
    v = 1;
}
class Sub extends Base {
    toJSON = ()=>"sub";
}
class Sup extends Base {
    w = 2;
}
class Own {
    v = 3;
    toJSON = (k)=>({
            k,
            v: 3
        });
}
class D {
    d = 1;
    toJSON = ()=>new Date(0);
}
class Hooked {
    toJSON() {
        return "method";
    }
}
class Two extends Hooked {
    x = 1;
}
function show(x) {
    return JSON.stringify({
        x
    });
}
function dynamic() {
    const a = {
        toJSON () {
            return "A";
        }
    };
    console.log(JSON.stringify(a));
    const c = {
        v: 1,
        toJSON () {
            return {
                w: 2
            };
        }
    };
    console.log(JSON.stringify(c), JSON.stringify({
        c
    }), JSON.stringify([
        c,
        1
    ]));
    const d = {
        v: 1,
        toJSON: (k)=>"D" + k
    };
    console.log(JSON.stringify({
        x: d
    }), JSON.stringify([
        d,
        d
    ]), JSON.stringify(d));
    const n = {
        v: 1,
        toJSON: 1
    };
    console.log(JSON.stringify(n), JSON.stringify({
        n
    }));
    const nul = {
        v: 1,
        toJSON: null
    };
    console.log(JSON.stringify(nul));
    const r = {
        v: 1
    };
    console.log(JSON.stringify(r));
    r["toJSON"] = ()=>"R";
    console.log(JSON.stringify(r), JSON.stringify({
        r
    }));
    const o = {
        v: 1,
        toJSON: null
    };
    o.toJSON = (k)=>({
            k,
            by: "o"
        });
    console.log(JSON.stringify(o), JSON.stringify({
        o
    }));
    const t = {
        v: 5,
        toJSON () {
            return this;
        }
    };
    console.log(JSON.stringify(t));
    console.log(JSON.stringify({
        d,
        c
    }, null, 2));
    console.log(JSON.stringify({
        x: d,
        y: c,
        z: 3
    }, (k, v)=>k === "w" ? 9 : v));
    console.log(JSON.stringify({
        x: d,
        y: c,
        z: 3
    }, [
        "x",
        "y",
        "v"
    ]));
    const nested = {
        toJSON () {
            return {
                inner: {
                    toJSON: ()=>"I"
                }
            };
        }
    };
    console.log(JSON.stringify(nested));
}
function typed() {
    const b = {
        toJSON () {
            return "B";
        }
    };
    console.log(JSON.stringify(b), JSON.stringify({
        b
    }), JSON.stringify([
        b
    ]));
    const k = {
        v: 1,
        toJSON: (key)=>key + "!"
    };
    console.log(JSON.stringify(k), JSON.stringify({
        q: k
    }), JSON.stringify([
        k,
        k
    ]));
    const m1 = {
        v: 1
    };
    const m2 = {
        v: 2,
        toJSON: ()=>"m2"
    };
    console.log(JSON.stringify(m1), JSON.stringify([
        m1,
        m2
    ]));
    const bs = [
        new Base(),
        new Sub(),
        new Sup()
    ];
    console.log(JSON.stringify(bs), JSON.stringify(new Sub()), JSON.stringify({
        b: bs[1]
    }));
    console.log(JSON.stringify(new Own()), JSON.stringify({
        own: new Own()
    }, null, 1));
    const j = {
        toJSON () {
            return "j";
        }
    };
    console.log(JSON.stringify(j), JSON.stringify({
        j
    }));
    console.log(JSON.stringify({
        q: k,
        b,
        m: m2
    }, (key, v)=>key === "b" ? "seen " + v : v));
    const u = [
        {
            v: 1,
            toJSON: 7
        },
        {
            v: 2,
            toJSON: ()=>"u"
        }
    ];
    console.log(JSON.stringify(u));
    const map = {
        a: b
    };
    console.log(JSON.stringify(map));
    console.log(JSON.stringify({
        v: {
            toJSON: "text"
        }
    }));
}
function records() {
    const r = {
        v: 1
    };
    r["toJSON"] = ()=>"R";
    const a = r;
    console.log(typeof a.toJSON, typeof r["toJSON"], typeof a["toJSON"]);
    console.log(JSON.stringify(a), JSON.stringify(r));
    const q = {
        toJSON: ()=>"q"
    };
    console.log(JSON.stringify(q), JSON.stringify([
        q
    ]));
    const p = {
        v: 1,
        toJSON: 3
    };
    console.log(JSON.stringify(p));
}
function mixed() {
    const own = {
        v: 1,
        toJSON (k) {
            return {
                k,
                v: this.v
            };
        }
    };
    console.log("%j", own);
    console.log("%j %s", {
        a: own
    }, "x");
    const both = {
        list: [
            own,
            {
                toJSON: ()=>null
            }
        ]
    };
    console.log(JSON.stringify(both));
    console.log(JSON.stringify(new D()));
    const m = new Hooked();
    console.log(JSON.stringify([
        m
    ]));
    console.log(JSON.stringify({
        t: new Two()
    }));
    const us = [
        {
            kind: "a",
            toJSON: ()=>"ua"
        },
        {
            kind: "b",
            v: 2
        }
    ];
    console.log(JSON.stringify(us));
    const tree = {
        v: 1,
        kids: [
            {
                v: 2,
                kids: [],
                toJSON: (k)=>"leaf" + k
            },
            {
                v: 3,
                kids: []
            }
        ]
    };
    console.log(JSON.stringify(tree), JSON.stringify(tree, null, 1).length);
    const maybe = {
        toJSON: null,
        w: 4
    };
    console.log(JSON.stringify(maybe), JSON.stringify([
        maybe
    ]));
    console.log(show({
        toJSON: ()=>5
    }), show({
        toJSON: 5
    }), show(own));
    const o2 = {
        a: 1,
        toJSON () {
            return [
                this.a
            ];
        }
    };
    o2.a = 7;
    console.log(JSON.stringify(o2), JSON.stringify({
        o2
    }, (k, v)=>v), JSON.stringify([
        o2
    ], null, "--"));
}
dynamic();
typed();
records();
mixed();
