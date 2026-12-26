// Node twin of object_assign_new.velt: prints its .out.

const big = (s)=>s.repeat(12);
function main() {
    const a = {
        a: 1
    };
    const a2 = {
        a: 2,
        s: big("s")
    };
    const b = {
        b: big("b"),
        l: [
            1,
            2
        ]
    };
    const one = Object.assign({}, a);
    one.a = 9;
    console.log(one, a, one === a);
    const two = Object.assign({}, a2, a, b);
    two.l.push(3);
    console.log(two, two.s, b.l);
    const r = {
        x: 1,
        y: 2
    };
    const copied = Object.assign({}, r);
    copied.z = 3;
    const merged = Object.assign({}, r, {
        y: 5
    });
    console.log(copied, r, merged);
    const mixed = {
        p: big("p"),
        q: {
            z: 1
        }
    };
    const m2 = Object.assign({}, mixed);
    m2.q.z = 2;
    m2.p = 1;
    console.log(m2, mixed);
    const none = undefined;
    console.log(Object.assign({}, a, none), Object.assign({}, a, {
        u: 5
    }));
    const more = Object.assign({
        c: 1
    }, a, {
        b: 2
    });
    const parts = Object.assign({}, {
        a: 1
    }, {
        b: "s"
    });
    console.log(more, more.b + more.c, parts, Object.assign({
        ...a2
    }, b, {
        a: 4
    }));
    const defaults = {
        size: 1,
        color: "red",
        on: true
    };
    const options = (o)=>Object.assign({}, defaults, o);
    console.log(options({}), options({
        color: "blue"
    }), defaults);
    let all = {};
    for(let i = 0; i < 3; i++){
        all = Object.assign({}, all, {
            ["k" + i]: i
        });
    }
    console.log(all);
    const n = {
        v: 1
    };
    const change = ()=>{
        n.v = 2;
        return {
            w: n.v
        };
    };
    const log = [];
    const seen = (name, value)=>{
        log.push(name);
        return value;
    };
    console.log(Object.assign({}, n, change()));
  const o = { i: 0 };
  console.log(Object.assign({}, o, { t: ++o.i }), Object.assign({}, { t: o.i }, { u: (o.i = 5) }, o));
    const ordered = Object.assign({
        k: seen("k", 1)
    }, seen("a", a), seen("b", {
        d: 2
    }));
    console.log(ordered, log.join());
    const any = {
        a: 7,
        w: [
            big("w")
        ]
    };
    const c = Object.assign({}, any);
    c.a = 1;
    console.log(c, any.a, c.w === any.w);
    const merge = (x, y)=>Object.assign({}, x, y);
    const both = merge(a, b);
    console.log(both.a, both.b);
}
main();
main();
