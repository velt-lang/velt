// Node twin of key_order_generic.velt.
function m(o, t) {
    return {
        ...o,
        t
    };
}
console.log("fn", JSON.stringify(m({
    w: 1
}, 4)), JSON.stringify(m({
    w: 1
}, "s")));
function lit(u) {
    return {
        ...{
            w: 2
        },
        t: u
    };
}
console.log("lit", JSON.stringify(lit(1)), Object.keys(lit("s")).join());
class S {
    static sm(o, t) {
        return {
            ...o,
            t
        };
    }
    im(o, t) {
        return {
            ...o,
            t
        };
    }
}
console.log("static", JSON.stringify(S.sm({
    w: 1
}, 4)), JSON.stringify(new S().im({
    w: 1
}, true)));
class G {
    o;
    constructor(o){
        this.o = o;
    }
    set(t) {
        return {
            ...this.o,
            t
        };
    }
    later(t) {
        return ()=>({
                ...this.o,
                t
            });
    }
}
console.log("class", JSON.stringify(new G({
    w: 1
}).set(4)), JSON.stringify(new G({
    w: 1
}).later("x")()));
function ext(p) {
    return {
        ...p,
        a: 5
    };
}
console.log("ext", JSON.stringify(ext({
    b: 1
})), JSON.stringify(ext({
    b: 1,
    a: 2
})));
function ext2(p) {
    return {
        z: 1,
        ...p,
        a: 5
    };
}
console.log("ext2", JSON.stringify(ext2({
    b: 1
})), JSON.stringify(ext2({
    c: 3,
    b: 1
})));
function bx(b, v) {
    return {
        ...b,
        v
    };
}
console.log("iface", JSON.stringify(bx({
    n: 1
}, 2)), JSON.stringify(bx({
    n: 1
}, "q")));
function wr(t) {
    const r = {
        b: 1
    };
    r.a = t;
    return r;
}
console.log("write", JSON.stringify(wr(3)), Object.keys(wr("s")).join());
function order(t) {
    return {
        b: t,
        a: 1
    };
}
function order2(f, t) {
    return f ? {
        b: t,
        a: 1
    } : {
        a: 1,
        b: t
    };
}
console.log("order", JSON.stringify(order(3)), JSON.stringify(order2(true, 3)), JSON.stringify(order2(false, 3)));
async function am(o, t) {
    const x = await Promise.resolve(t);
    return {
        ...o,
        t: x
    };
}
console.log("async", JSON.stringify(await am({
    w: 1
}, 4)));
function* gm(o, t) {
    yield {
        ...o,
        t
    };
}
for (const x of gm({
    w: 1
}, 4)){
    console.log("gen", x, JSON.stringify(x));
}
const clo = (o)=>(t)=>({
            ...o,
            t
        });
console.log("closure", clo({
    w: 1
})(3), clo({
    w: 1
})("k"));
function two(a, b, o) {
    return {
        ...o,
        a,
        b
    };
}
console.log("two", two(1, "b", {
    b: "x"
}), two(1, 2, {
    b: 3
}), two(1, 2, {}));
function part(o) {
    return {
        ...o,
        c: 1
    };
}
console.log("part", part({
    b: 1,
    a: 2
}), part({
    a: 1,
    b: 2
}));
function arr(xs, t) {
    return xs.map((x)=>({
            ...x,
            t
        }));
}
console.log("arr", JSON.stringify(arr([
    {
        w: 1
    },
    {},
    {
        t: 1,
        w: 2
    }
], 4)));
function nest(o, t) {
    return {
        p: {
            ...o.p,
            t
        },
        q: 1
    };
}
console.log("nest", JSON.stringify(nest({
    p: {
        w: 1
    }
}, 4)));
function ro(o, t) {
    return {
        ...o,
        t
    };
}
console.log("ro", JSON.stringify(ro({
    w: 1
}, 4)));
function forin(o, t) {
    let s = "";
    const r = {
        ...o,
        t
    };
    for(const k in r){
        s += k;
    }
    return s;
}
console.log("forin", forin({
    w: 1
}, 4));
function m2(o, t) {
    return {
        ...o,
        t
    };
}
const o = JSON.parse('{"w":1,"t":2}');
const o2 = JSON.parse('{"t":2,"w":1}');
console.log(JSON.stringify(m2(o, 4)), JSON.stringify(m2(o2, 4)));
function ks(o) {
    return Object.keys(o).join();
}
console.log(ks(o), ks(o2));
function up(p) {
    return {
        ...p,
        a: 5
    };
}
console.log(JSON.stringify(up({
    b: 1
})));
const pq = {};
pq.b = 1;
pq.a = 2;
console.log(JSON.stringify(up(pq)), JSON.stringify({
    ...pq,
    a: 3
}));
function mix(p, q) {
    return {
        ...q,
        ...p,
        c: 0
    };
}
console.log(JSON.stringify(mix({
    a: 1
}, {
    b: 2
})), JSON.stringify(mix({}, {
    b: 2,
    a: 9
})));
function setSel(s, x) {
    return {
        ...s,
        sel: x
    };
}
let s = {
    busy: true,
    items: [
        "a"
    ]
};
s = setSel(s, "a");
console.log(JSON.stringify(s));
let s2 = {
    items: []
};
s2 = setSel(s2, {
    id: 1
});
s2 = {
    ...s2,
    busy: false
};
console.log(JSON.stringify(s2), s2);
class Store {
    s;
    constructor(){
        this.s = {
            busy: false,
            items: []
        };
    }
    set(x) {
        this.s = {
            ...this.s,
            sel: x
        };
        return this;
    }
    static of(x) {
        return {
            ...{
                busy: true,
                items: []
            },
            sel: x
        };
    }
}
console.log(JSON.stringify(new Store().set(3).s), JSON.stringify(Store.of("z")));
