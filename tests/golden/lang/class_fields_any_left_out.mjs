// Node twin of class_fields_any_left_out.velt: prints its .out.

class A {
    v;
    constructor(set){
        if (set) {
            this.v = 1;
        }
    }
}
class B {
    v;
    seen;
    constructor(){
        this.seen = String(this.v);
        this.v = 3;
    }
}
console.log(new A(true), new A(false), new B());
class Loop {
    v;
    n = 0;
    constructor(k){
        for(let i = 0; i < k; i++){
            this.v = i;
        }
    }
}
class Try {
    v;
    constructor(bad){
        try {
            if (bad) {
                throw new Error("x");
            }
            this.v = "ok";
        } catch (e) {
            console.log("caught", this.v);
        }
    }
}
class Early {
    v;
    constructor(k){
        if (k > 1) {
            return;
        }
        this.v = k;
    }
}
class Both {
    v;
    constructor(k){
        if (k > 1) {
            this.v = "big";
        } else {
            this.v = "small";
        }
    }
}
class Handed {
    v;
    constructor(){
        this.show();
        this.v = {
            a: 1
        };
        this.show();
    }
    show() {
        console.log("v", this.v);
    }
}
class Logical {
    v;
    w;
    constructor(k){
        if (k) {
            this.v = 0;
        }
        this.v ??= 7;
        this.w ||= "w";
    }
}
class Sw {
    v;
    constructor(k){
        switch(k){
            case 1:
                this.v = "one";
                break;
            default:
                break;
        }
    }
}
class Clo {
    v;
    f;
    constructor(){
        this.f = ()=>this.v;
        this.v = 5;
    }
}
class Self {
    v;
    constructor(){
        this.v = [
            this.v
        ];
    }
}
class Base {
    k;
    constructor(a){
        if (a > 0) {
            this.k = a;
        }
    }
}
class Der extends Base {
    d;
    constructor(a){
        super(a);
        if (a > 1) {
            this.d = this.k;
        }
    }
}
class Arr {
    v;
    w;
    constructor(p){
        [this.v, this.w] = p;
    }
}
console.log(new Loop(0), new Loop(3));
console.log(new Try(true), new Try(false));
console.log(new Early(1), new Early(2), new Both(1), new Both(2));
new Handed();
console.log(new Logical(true), new Logical(false), new Sw(1), new Sw(2));
const clo = new Clo();
console.log(clo.f(), new Self(), new Der(0), new Der(1), new Der(2), new Arr([
    1,
    2
]));
clo.f = ()=>0;
console.log(Object.keys(new Early(2)), JSON.stringify(new Early(2)), "v" in new Early(3));
class P {
    m() {
        return 1;
    }
}
class Q extends P {
    v;
    constructor(a){
        if (a) {
            super();
            this.v = 1;
        } else {
            super();
            this.v = 2;
        }
    }
}
console.log(new Q(true), new Q(false));
class S {
    cur;
    static n;
    static z;
}
class U extends S {
    f() {
        this.cur = "s";
    }
}
const u = new U();
console.log(u, u.cur, S.n, S.z);
u.f();
S.n = 3;
console.log(u, S.n);
class Bag {
    data;
    more;
    constructor(){}
}
console.log(new Bag(), Object.keys(new Bag()));
