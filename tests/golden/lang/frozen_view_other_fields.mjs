// Twin of frozen_view_other_fields.velt (Node 22).

function back(x) {
    return x;
}
function dynamic() {
    const src = {
        a: 1,
        b: 2
    };
    const p = src;
    Object.freeze(p);
    const v = back(p);
    try {
        v.a = 9;
    } catch (e) {
        console.log("a", e.message);
    }
    try {
        src.b = 9;
    } catch (e) {
        console.log("b", e.message);
    }
    console.log(v.a, v.b, Object.isFrozen(p));
}
function put(r) {
    try {
        r.b = 10;
        r.c = "z";
        console.log("put");
    } catch (e) {
        console.log("put", e.message);
    }
}
function own() {
    const first = {
        a: 1,
        b: 2,
        c: "x"
    };
    const second = {
        a: 3,
        b: 4,
        c: "y"
    };
    const list = [
        first,
        second,
        {
            a: 5,
            z: 1
        }
    ];
    for (const x of list){
        const p = x;
        if (p.a === 3) {
            Object.freeze(p);
        }
    }
    put(first);
    put(second);
    list[2].z = 7;
    console.log(JSON.stringify(list));
}
function views() {
    const src = {
        a: 1,
        b: 2
    };
    const p = src;
    const q = src;
    Object.freeze(p);
    try {
        q.b = 9;
    } catch (e) {
        console.log("q", e.message);
    }
    console.log(q.b, p.a, Object.isFrozen(q));
}
function loose() {
    const o = {
        a: 1,
        d: "d"
    };
    const src = o;
    const p = src;
    Object.freeze(p);
    try {
        o.d = "e";
    } catch (e) {
        console.log("d", e.message);
    }
    console.log(o.a, o.d);
}
dynamic();
own();
views();
loose();
const px = new Proxy({
    z: 1
}, {});
console.log(px.z);
