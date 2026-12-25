class Prim {
    n;
    constructor(n = 0){
        this.n = n;
    }
    [Symbol.toPrimitive](hint) {
        return `P${this.n}<${hint}>`;
    }
    toString() {
        return "never";
    }
}
class Num {
    [Symbol.toPrimitive](hint) {
        return hint === "string" ? 7 : 8;
    }
}
class NoArg {
    [Symbol.toPrimitive]() {
        return "na";
    }
}
class Base {
    b = 1;
}
class Sub extends Base {
    [Symbol.toPrimitive](h) {
        return "sub " + h;
    }
}
class Sub2 extends Prim {
    toString() {
        return "sub2";
    }
}
class Plain {
    toString() {
        return "plain";
    }
}
class PSub extends Plain {
    [Symbol.toPrimitive](h) {
        return "psub";
    }
}
const ps = [
    new Prim(1),
    new Prim(2)
];
console.log(ps.join("-"), String(ps), `${ps}`, "" + ps, ps.toString());
const op = [
    new Prim(),
    null
];
console.log(op.join("-"));
const ou = [
    undefined,
    new Prim(3),
    null
];
console.log(`${ou}`);
const un = [
    new Prim(4),
    5,
    "six"
];
console.log(un.join(), String(un));
const nested = [
    [
        new Prim(1)
    ],
    [
        new Prim(2),
        new Prim(3)
    ]
];
console.log(nested.join(";"), `${nested}`);
const tup = [
    new Prim(9),
    1,
    new Num()
];
console.log(String(tup), `${tup}`, tup.join("/"));
console.log([
    new Num(),
    new Num()
].join(), [
    new NoArg()
].join(), `${[
    new NoArg()
]}`);
const bs = [
    new Base(),
    new Sub()
];
console.log(bs.join("|"), `${bs}`);
const pl = [
    new Plain(),
    new PSub()
];
console.log(pl.join("|"), `${pl}`);
console.log([
    new Sub2(6)
].join());
class HN {
    n = 5;
    go() {}
    [Symbol.toPrimitive](h) {
        return "hn " + h;
    }
}
const hs = [
    new HN()
];
console.log(hs.join("|"), `${hs}`, String(hs[0]), "" + hs[0]);
console.log(String(un[0]), `${un[0]}`, "" + un[0], un[0] + "z");
let uu = "u";
uu += un[0];
console.log(uu);
class VO {
    valueOf() {
        return 3;
    }
    toString() {
        return "vo";
    }
}
class VB {
}
class VS extends VB {
    valueOf() {
        return 4;
    }
}
const vb = [
    new VS()
];
console.log("" + [
    new VO()
], "" + vb);
const as = [
    new Prim(1),
    new Num()
];
console.log(as.join(), `${as}`);
const ro = ps;
console.log(ro.join("+"));
function gen(xs) {
    return xs.join("~") + `${xs}` + String(xs);
}
console.log(gen(ps), gen(op), gen(pl));
class Box {
    xs = [];
    add(x) {
        this.xs.push(x);
        return this;
    }
    text() {
        return `[${this.xs}]`;
    }
}
console.log(new Box().add(new Prim(8)).text());
async function f() {
    await Promise.resolve();
    return ps.map((p)=>p).join();
}
console.log(await f());
let s = "s";
s += ps;
console.log(s, "x" + tup, ps + "y");
console.log("a".concat(ps));
const ob = {
    p: ps
};
console.log(`${ob.p}`, `${ob}`);
console.log(ps.reverse().join(), new Set(ps).size, [
    ...new Set(ps)
].join(), Array.from(new Map([
    [
        1,
        new Prim(1)
    ]
]).values()).join());
