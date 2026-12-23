// Node twin of as_const_members.velt: prints its .out.

const f = (p)=>p.u === null ? "n" : p.u.t;
const v = {
    t: "b",
    u: {
        t: "a"
    }
};
console.log(f(v));
function area(s) {
    return s.kind === "circle" ? s.r * 3 : s.side ** 2;
}
const c = {
    kind: "circle",
    r: 2
};
const sq = {
    kind: "square",
    side: 3
};
console.log(area(c), area(sq), c.kind.length, `${sq.kind}!`);
function make(r) {
    return {
        kind: "circle",
        r
    };
}
console.log(area(make(1)), [
    1,
    2
].map((r)=>make(r)).map(area));
const shapes = [
    {
        kind: "circle",
        r: 1
    },
    {
        kind: "circle",
        r: 4
    }
];
console.log(shapes.map(area));
const s = "b";
let y = s;
const held = {
    s,
    n: 1,
    on: true
};
const typed = held;
console.log(y, typed.s, typed.n, typed.on);
class Node2 {
    build() {
        return {
            t: "b",
            u: null
        };
    }
}
console.log(f(new Node2().build()));
async function later() {
    return {
        t: "b",
        u: {
            t: "a"
        }
    };
}
later().then((p)=>console.log(f(p)));
function id(x) {
    return x;
}
console.log(f(id({
    t: "b",
    u: {
        t: "a"
    }
})));
const cond = {
    t: "b",
    u: Math.random() > 2 ? null : {
        t: "a"
    }
};
console.log(f(cond));
