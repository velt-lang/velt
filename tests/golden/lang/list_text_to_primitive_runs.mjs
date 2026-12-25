class Obj {
    [Symbol.toPrimitive](_h) {
        return {};
    }
}
class Sym {
    [Symbol.toPrimitive](_h) {
        return Symbol("q");
    }
}
const os = [
    new Obj()
];
const ss = [
    null,
    new Sym()
];
function join() {
    try {
        return os.join();
    } catch (e) {
        return "caught " + (e instanceof TypeError);
    }
}
function tmpl() {
    try {
        return `${os}`;
    } catch (e) {
        return e.message;
    }
}
function plus() {
    try {
        return "" + ss;
    } catch (e) {
        return e.message;
    }
}
function nested() {
    try {
        return [
            os,
            os
        ].join(";");
    } catch (e) {
        return e.message;
    }
}
console.log(join(), "|", tmpl(), "|", plus(), "|", nested());
async function a() {
    try {
        await Promise.resolve();
        console.log(`${ss}`);
    } catch (e) {
        console.log("async", e.message);
    }
}
await a();
const log = [];
class L {
    n;
    constructor(n){
        this.n = n;
    }
    [Symbol.toPrimitive](h) {
        log.push(h + this.n);
        return String(this.n);
    }
}
const ls = [
    new L(1),
    new L(2)
];
console.log(`${log.length}${ls}${log.length}${ls[0]}`, log.join());
console.log([
    1,
    2
].map((n)=>new L(n)) + "!", log.length);
class R {
    n;
    constructor(n){
        this.n = n;
    }
    [Symbol.toPrimitive](_h) {
        rs = [];
        return "r" + this.n;
    }
}
let rs = [
    new R(1),
    new R(2)
];
console.log(rs.join("-"), rs.length);
rs = [
    new R(3),
    new R(4)
];
console.log(`${rs}`, rs.length);
const f = {
    xs: [
        new R(5),
        new R(6)
    ]
};
console.log(f.xs.join("+"));
class S {
    n;
    constructor(n){
        this.n = n;
    }
    [Symbol.toPrimitive](_h) {
        ys.length = 1;
        return "s" + this.n;
    }
}
const ys = [
    new S(1),
    new S(2),
    new S(3)
];
console.log(`${ys}`);
ys.push(new S(5));
console.log(ys.join("-"));
class Q {
    n;
    constructor(n){
        this.n = n;
    }
    [Symbol.toPrimitive](_h) {
        for(let i = 0; i < 50; i++){
            ts.push([
                new Q(7),
                new Q(8)
            ]);
        }
        return "q" + this.n;
    }
}
const ts = [
    [
        new Q(1),
        new Q(2)
    ],
    [
        new Q(3),
        new Q(4)
    ]
];
console.log(`${ts}`, ts.length);
