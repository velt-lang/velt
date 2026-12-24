const src = ()=>({
        a: 1,
        x: 2
    });
const psrc = {
    k: "k",
    more: [
        1
    ]
};
let count = 0;
function local() {
    const t = src();
    const s = {
        ...t,
        q: (t.late = 5, 1)
    };
    console.log(s, t);
    const u = {
        a: 2
    };
    const v = {
        ...u,
        q: (u.late = 5, 1)
    };
    console.log(v, u);
    const bump = ()=>{
        t.late = ++count;
        delete t.x;
        return count;
    };
    console.log({
        ...t,
        q: bump()
    }, {
        ...t,
        r: bump(),
        ...u,
        z: bump()
    }, t);
}
local();
function param(t) {
    const put = ()=>{
        t.a = 9;
        t.more = 1;
        return 0;
    };
    const w = {
        ...t,
        q: put()
    };
    console.log(w, t);
}
param(src());
param({
    a: 4,
    b: "b"
});
const p = psrc;
const list = [
    p,
    {
        k: "2"
    }
];
const twice = list.map((x, i)=>({
        ...x,
        n: (x.i = i, i)
    }));
console.log(twice, list);
class Holder {
    t = src();
    p = {
        k: "h"
    };
    touch() {
        this.t.late = 1;
        this.p.late = 2;
        return 3;
    }
}
const h = new Holder();
console.log({
    ...h.t,
    ...h.p,
    z: h.touch()
}, h);
console.log({
    ...h.t,
    ...h.p,
    z: h.touch()
});
