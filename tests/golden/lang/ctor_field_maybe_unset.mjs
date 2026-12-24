var Kind = /*#__PURE__*/ function(Kind) {
    Kind[Kind["A"] = 0] = "A";
    Kind[Kind["B"] = 1] = "B";
    return Kind;
}(Kind || {});
class Box {
    v;
    constructor(v){
        this.v = v;
    }
}
class All {
    n;
    s;
    b;
    k;
    u;
    o;
    t;
    m;
    constructor(c){
        if (c) {
            this.n = 0;
            this.s = "";
            this.b = false;
            this.k = 0;
            this.u = "";
            this.o = {
                x: 0
            };
            this.t = [
                0,
                ""
            ];
            this.m = "a";
        }
        this.n ??= 3;
        this.s ??= "d";
        this.b ??= true;
        this.k ??= 1;
        this.u ??= new Box(3);
        this.o ??= {
            x: 9
        };
        this.t ??= [
            9,
            "z"
        ];
        this.m ??= "b";
    }
}
class Or {
    n;
    u;
    constructor(c){
        if (c) {
            this.n = 5;
            this.u = "s";
        }
        this.n ||= 4;
        this.u ||= new Box(2);
    }
}
class Method {
    n;
    s;
    constructor(k){
        this.init(k);
        this.n ??= 3;
        this.s ??= "none";
    }
    init(k) {
        if (k > 0) {
            this.n = k - 1;
        }
        if (k > 1) {
            const f = ()=>{
                this.s = "f";
            };
            f();
        }
    }
}
class Sub extends Method {
    z;
    constructor(k){
        super(k);
        if (k === 1) {
            this.z = 0;
        }
        this.z ??= this.n + 10;
    }
}
function put(p) {
    p.n = 0;
    p.n += 0;
}
class Passed {
    n;
    constructor(c){
        if (c) {
            put(this);
        }
        this.n ??= 8;
    }
}
class Taken {
    n;
    constructor(k){
        if (k === 1) {
            [this.n] = [
                0
            ];
        }
        if (k === 2) {
            ({ n: this.n } = {
                n: 0
            });
        }
        try {
            if (k === 3) {
                throw new Error("before");
            }
            if (k === 4) {
                this.n = 0;
            }
        } catch  {}
        this.n ??= 6;
    }
}
class Generic {
    v;
    constructor(c, a, b){
        if (c) {
            this.v = a;
        }
        this.v ??= b;
    }
}
const list = [];
function viaInterface(x) {
    x.n = 0;
}
function viaParam(x) {
    x.n = 0;
}
function same(p) {
    return p;
}
class Paths {
    n;
    s;
    o;
    constructor(way){
        const me = this;
        const held = {
            c: this
        };
        list.push(this);
        switch(way){
            case 0:
                viaInterface(this);
                break;
            case 1:
                viaParam(this);
                break;
            case 2:
                same(this).n = 0;
                break;
            case 3:
                held.c.n = 0;
                break;
            case 4:
                list[list.length - 1].n = 0;
                break;
            case 5:
                me.n = 0;
                break;
            case 6:
                me["n"] = 0;
                break;
            case 7:
                Reflect.set(this, "n", 0);
                break;
            case 8:
                Object.assign(this, {
                    n: 0
                });
                break;
            case 9:
                held.c.n = 1;
                held.c.n -= 1;
                break;
            case 10:
                [held.c.n] = [
                    0
                ];
                break;
            case 11:
                held.c.s = "";
                held.c.o = {
                    x: 0
                };
                break;
            case 12:
                me.s = "";
                me.o = {
                    x: 0
                };
                break;
            case 13:
                this["n"] = 0;
                break;
        }
        this.n ??= 3;
        this.s ??= "d";
        this.o ??= {
            x: 5
        };
    }
    way() {
        return this.n;
    }
}
function main() {
    for (const c of [
        true,
        false
    ]){
        const a = new All(c);
        console.log(a);
        console.log(JSON.stringify(a), Object.keys(a).length, JSON.stringify({
            ...a
        }));
        console.log(JSON.stringify(new Or(c)), new Passed(c).n);
    }
    console.log(JSON.stringify([
        0,
        1,
        2
    ].map((k)=>new Method(k))));
    console.log(JSON.stringify([
        0,
        1
    ].map((k)=>new Sub(k))));
    console.log([
        0,
        1,
        2,
        3,
        4
    ].map((k)=>new Taken(k).n).join());
    console.log(new Generic(false, 0, 2).v, new Generic(true, 0, 2).v);
    console.log(JSON.stringify(new Generic(false, "a", new Box(2)).v));
    console.log(new Generic(false, new Box(1), new Box(4)).v.v);
    for(let way = 0; way < 15; way++){
        console.log(way, JSON.stringify(new Paths(way)));
    }
    list.length = 0;
    const a = new Or(false);
    a.n = 0;
    const keys = [];
    for(const k in a){
        keys.push(k);
    }
    console.log(keys.join(), a.n, Object.entries(a).length);
}
main();
