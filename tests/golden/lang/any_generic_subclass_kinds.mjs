class B {
    k = 1;
}
class G extends B {
    v;
    constructor(v){
        super(), this.v = v;
    }
}
class H extends G {
    h = "h";
}
class Fixed extends G {
    u;
    constructor(u){
        super(3), this.u = u;
    }
}
function pick(i) {
    if (i === 0) {
        return new G(1);
    }
    if (i === 1) {
        return new H(2);
    }
    if (i === 2) {
        return new Fixed("u");
    }
    if (i === 3) {
        return new H(8);
    }
    return new B();
}
for(let i = 0; i < 5; i++){
    const x = pick(i);
    if (x instanceof G) {
        const g = x;
        console.log(i, g.v, g.k);
        g.k = 5;
        console.log(x.k, x.h, x.u);
    } else {
        console.log(i, "no");
    }
}
const m = new Map();
const b0 = pick(0);
m.set(b0, "zero");
console.log(m.get(b0), m.get(pick(0)));
const { v, ...rest } = pick(1);
console.log(v, rest);
const copy = {
    ...pick(2)
};
console.log(copy);
const arr = [
    pick(0),
    pick(3)
];
console.log(arr.map((x)=>x.v).join(), structuredClone({
    a: 1
}).a);
