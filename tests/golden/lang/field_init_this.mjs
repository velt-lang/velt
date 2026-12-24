// The program of field_init_this.velt, without its types.
class Counter {
    n = 1;
    twice = this.n * 2;
    inc = ()=>{
        this.n++;
        return this.n;
    };
    add = (k)=>{
        this.n += k;
        return this.get();
    };
    get() {
        return this.n;
    }
    label = `c${this.n}`;
    list = [
        this.n,
        this.twice
    ];
    nested = {
        v: this.n,
        f: ()=>this.n * 10
    };
}
const c = new Counter();
c.inc();
const f = c.add;
console.log(f(5), c.n, c.twice, c.label, c.list, c.nested.v, c.nested.f());
class Base {
    x = 10;
    show() {
        return "b" + this.x;
    }
}
class Sub extends Base {
    y = this.x + 1;
    s = this.show();
    h = ()=>this.y + this.x;
    z = super.show();
}
const s = new Sub();
s.x = 20;
console.log(s.y, s.s, s.h(), s.z);
class WithCtor extends Base {
    q = this.x * 3;
    r;
    constructor(q){
        super();
        this.r = q + this.q;
    }
    go = ()=>this.r;
}
console.log(new WithCtor(4).go());
class P {
    a;
    b;
    constructor(a, b){
        this.a = a;
        this.b = b;
    }
    run = ()=>this.a + this.b;
}
console.log(new P(3, "z").run());
class G {
    items = [];
    push = (v)=>{
        this.items.push(v);
        return this;
    };
    size = ()=>this.items.length;
}
console.log(new G().push("a").push("b").size());
class Err3 extends Error {
    code = this.message.length;
    tag = ()=>this.name + this.code;
}
console.log(new Err3("four").code, new Err3("abc").tag());
class Node1 {
    self = this;
    kids = [
        this
    ];
}
const n = new Node1();
console.log(n.self === n, n.kids[0] === n);
class Btn {
    clicks = 0;
    onClick = async (k)=>{
        await null;
        this.clicks += k;
        return this.clicks;
    };
}
const b = new Btn();
console.log(await b.onClick(2), await b.onClick(3));
class Shadow {
    limit = 5;
    m = (limit)=>limit + this.limit;
    o = {
        limit: 1,
        get () {
            return this.limit;
        }
    };
    constructor(limit){
        this.limit = limit;
    }
}
console.log(new Shadow(9).m(1), new Shadow(9).o.get());
