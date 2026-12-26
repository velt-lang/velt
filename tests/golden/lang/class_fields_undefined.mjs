class Node2 {
    value;
    next;
    prev;
    tag;
}
class Poller {
    timer;
    m;
    n = 1;
    cb;
    k;
    start(f) {
        this.cb = f;
        this.timer ??= 1;
        setTimeout(()=>{
            this.timer = undefined;
            this.cb?.();
        }, 1);
    }
    get on() {
        return this.timer !== undefined;
    }
}
const p = new Poller();
console.log(p.on, p.m, p.k, Object.keys(p));
p.start(()=>{
    console.log("fired", p.on);
});
console.log(p.on, p.cb !== undefined);
const n = new Node2();
console.log(n, "value" in n, JSON.stringify(n));
n.value = 3;
n.next = new Node2();
n.next.value = 4;
console.log(n.value, n.next?.value, n.next?.next);
class Any1 {
    data;
    more;
}
const a = new Any1();
console.log(a, a.data === undefined, typeof a.more);
a.data = {
    x: 1
};
a.more = "s";
console.log(a, a.data.x);
class Any2 {
    data;
    q;
    z = 1;
    constructor(b){
        this.z = b ? 2 : 3;
    }
}
console.log(new Any2(true));
class Any3 extends Any2 {
    extra;
    own;
}
const c = new Any3(false);
console.log(c, c.extra ?? "none");
c.extra = [
    1
];
console.log(c.extra.length);
class St {
    static cur;
    static an;
    static get() {
        return St.cur ??= new St();
    }
    id;
}
console.log(St.cur, St.an, St.get() === St.get(), St.cur?.id);
St.an = 5;
console.log(St.an + 1);
class E2 extends Error {
    code;
    info;
}
const e = new E2("m");
console.log(e.code, e.info, e.message, Object.keys(e));
e.code = 4;
console.log(e.code);
class Anon {
    w;
}
console.log(new Anon().w);
class Ab {
    s;
}
class Co extends Ab {
    r;
}
console.log(new Co());
const xs = [
    new Node2(),
    new Node2()
];
xs[0].next = xs[1];
xs[1].value = "v";
for (const x of xs){
    console.log(x.value, x.next?.value);
}
class B {
    q = 5;
}
class D extends B {
    w;
}
console.log(new D());
