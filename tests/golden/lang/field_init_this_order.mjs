// The program of field_init_this_order.velt, without its types.
const log = [];
function say(s, v) {
    log.push(s);
    return v;
}
class A {
    a = say("a", 1);
    b = say("b" + this.a, this.a + 1);
    constructor(){
        say("ctorA", 0);
        this.a = 100;
    }
}
class B extends A {
    c = say("c" + this.a, this.b);
    d = say("d", 4);
    constructor(){
        say("pre", 0);
        super();
        say("ctorB" + this.c, 0);
    }
}
class C extends B {
    b = say("cb", this.c * 2);
    e = say("e" + this.b, ()=>this.d);
}
const c = new C();
console.log(log.join(" "), c.a, c.b, c.c, c.e());
class E1 {
    m = 2;
    g = ()=>this.m;
}
console.log(new E1().g());
class Shape {
    label = ()=>"area " + this.area();
    static made = 0;
    id = ++Shape.made;
    tag = "#" + this.id;
}
class Sq extends Shape {
    s;
    constructor(s){
        super(), this.s = s;
    }
    area() {
        return this.s * this.s;
    }
}
const q = new Sq(3);
console.log(q.label(), q.tag, new Sq(1).tag);
class Priv {
    #n = 2;
    #dbl = this.#n * 2;
    get = ()=>this.#dbl;
}
console.log(new Priv().get());
class Fluent {
    v = 0;
    add = (n)=>{
        this.v += n;
        return this;
    };
    map = (f)=>f(this.v);
}
console.log(new Fluent().add(2).add(3).v);
class Lazy {
    cache = new Map();
    load = (k)=>{
        if (!this.cache.has(k)) {
            this.cache.set(k, k.length);
        }
        return this.cache.get(k);
    };
}
const z = new Lazy();
z.load("abc");
console.log(z.load("abc"), z.cache.size);
class Up {
    pre = "^";
    other = {
        handle: (s)=>this.pre + s
    };
    handle(s) {
        return this.other.handle(s);
    }
}
const h = new Up();
console.log(h.handle("x"));
class Gen {
    init;
    constructor(init){
        this.init = init;
    }
    def = ()=>this.init;
    both = (u)=>[
            this.init,
            u
        ];
}
console.log(new Gen(4).def(), new Gen(4).both("u"));
console.log(JSON.stringify(new Sq(2)), Object.keys(new B()));
