// Node twin of instanceof_union_field.velt: prints its .out.

class C {
    n = 1;
}
class D extends C {
    d = "d";
}
class E1 {
    e = true;
}
const x = {
    t: new C()
};
console.log(x.t instanceof C ? x.t.n : "other");
console.log(x.t instanceof C ? "C" : x.t.c);
class Box {
    t = null;
    u = "s";
}
function show(b) {
    if (b.t instanceof C) {
        b.t.n++;
        return "n" + b.t.n;
    }
    if (b.t === null) {
        return "null";
    }
    return "c" + b.t.c;
}
function which(b) {
    if (b.u instanceof C) {
        return `C ${b.u.n}`;
    }
    if (b.u instanceof E1) {
        return `E ${b.u.e}`;
    }
    return b.u.toUpperCase();
}
const b = new Box();
console.log(show(b), which(b));
b.t = {
    c: 5
};
b.u = new E1();
console.log(show(b), which(b));
b.t = new D();
b.u = new D();
console.log(show(b), which(b), show(b));
function reset(q) {
    if (q.t instanceof C) {
        q.t = {
            c: 1
        };
        return "reset";
    }
    return "no";
}
console.log(reset(b), reset(b));
const deep = {
    a: {
        b: x
    }
};
if (!(deep.a.b.t instanceof C)) {
    console.log(deep.a.b.t.c);
} else {
    console.log(deep.a.b.t.n);
}
while(x.t instanceof C){
    x.t = {
        c: x.t.n + 1
    };
}
console.log(x.t.c);
let g = {
    t: new D()
};
console.log(g.t instanceof C && g.t.n > 0, g.t instanceof D);
class G {
    v;
    constructor(v){
        this.v = v;
    }
    get() {
        return this.v instanceof Error ? this.v.message : this.v;
    }
}
console.log(new G(4).get(), new G(new Error("bad")).get());
async function later(q) {
    await null;
    return q.u instanceof C ? "C" + q.u.n : "no";
}
later(b).then((s)=>console.log(s));
