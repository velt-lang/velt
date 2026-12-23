const log = [];
class C {
    n = 2;
    get plain() {
        log.push("get");
        return 5;
    }
    get g() {
        log.push("g");
        return (x)=>x * this.n;
    }
    get dyn() {
        return (a, ...rest)=>[
                a,
                rest.length
            ];
    }
    get maybe() {
        return this.n > 2 ? (x)=>x + "?" : undefined;
    }
    get asy() {
        return async (x)=>{
            if (x > 3) {
                throw new Error("big " + x);
            }
            return x + this.n;
        };
    }
    get thrower() {
        return ()=>{
            throw new RangeError("inner");
        };
    }
    get bad() {
        throw new RangeError("getter");
    }
}
class D extends C {
    v;
    constructor(v){
        super(), this.v = v;
    }
    get both() {
        return (y)=>[
                this.v,
                y
            ];
    }
}
const c = new C();
const d = new D("s");
console.log(c.g(6), d.g(7), c.dyn(1, 2, 3), d.both("t"));
function kinds(i) {
    try {
        if (i === 0) {
            c.plain();
        }
        if (i === 1) {
            return c.maybe("x");
        }
        if (i === 2) {
            return c.thrower();
        }
        if (i === 3) {
            return c.bad();
        }
        c.n = 3;
        return c.maybe("x");
    } catch (e) {
        return e.name + " " + e.message;
    }
}
for(let i = 0; i < 5; i++){
    console.log(kinds(i));
}
const o = {
    k: 3,
    get h () {
        return (s)=>s + this.k;
    }
};
console.log(o.h("a"), o["h"]("b"));
const key = "g";
console.log(c[key](2), log.join());
async function main() {
    console.log(await c.asy(1));
    try {
        await c.asy(9);
    } catch (e) {
        console.log(e.message);
    }
}
main();
