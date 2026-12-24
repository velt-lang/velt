// Node twin of any_union_cast_own_code.velt.
function y(e) {
    return e.t === "b" ? e.y : "no";
}
class Store {
    t = "b";
    y = "0";
    subs = [];
    set(v) {
        this.y = v;
    }
    chain(v) {
        this.y = v;
        return this;
    }
    set next(v) {
        this.y = v;
    }
    update(v) {
        this.y = v;
        for (const s of this.subs){
            s();
        }
    }
}
const g = new Store();
const s = g;
const e = s;
g.set("method");
console.log(y(e));
s.set("through any");
console.log(y(e));
g.chain("one").chain("two");
console.log(y(e));
g.next = "accessor";
console.log(y(e));
[
    "cb1",
    "cb2"
].forEach((v)=>g.set(v));
console.log(y(e));
g.subs.push(()=>console.log("seen " + y(e)));
g.update("stored");
g.subs = [];
class Child extends Store {
    more = 1;
}
const child = new Child();
const inherited = child;
child.set("inherited");
console.log(y(inherited));
class Inner {
    q = 1;
    up() {
        this.q++;
    }
}
class Outer {
    t = "in";
    p = new Inner();
}
const outer = new Outer();
const within = outer;
outer.p.up();
console.log(within.t === "in" ? within.p.q : 0);
let n = "g0";
class Live {
    t = "b";
    get y() {
        return n;
    }
}
const live = new Live();
n = "g1";
console.log(y(live));
class Hidden {
    t = "b";
    #v = "h0";
    get y() {
        return this.#v;
    }
    bump() {
        this.#v = "h1";
    }
}
const hidden = new Hidden();
const h = hidden;
hidden.bump();
console.log(y(h));
class Text {
    t = "b";
    n = 0;
    get y() {
        return "c" + this.n;
    }
    bump() {
        this.n++;
    }
}
const text = new Text();
const c = text;
text.bump();
console.log(y(c), y(c));
let reads = 0;
class Counted {
    t = "b";
    get y() {
        reads++;
        return "r" + reads;
    }
}
const counted = new Counted();
console.log(reads, y(counted), y(counted), reads);
class Asked {
    t = "b";
    y = "y";
    get other() {
        console.log("not asked for");
        return "";
    }
}
console.log(y(new Asked()));
class Shown {
    t = "b";
    y = "s";
    toString() {
        return "<" + this.y + ">";
    }
}
const shown = new Shown();
console.log(String(shown), `${shown}`);
const literal = {
    t: "b",
    y: "l",
    get z () {
        return "z";
    }
};
console.log(y(literal));
function q(e) {
    return e.t === "a" ? e.p.q : 0;
}
let at = 1;
const nested = {
    t: "a",
    p: {
        get q () {
            return at;
        }
    }
};
const n1 = nested;
const part = {
    get q () {
        return at * 10;
    }
};
const n2 = {
    t: "a",
    p: part
};
const typed = {
    t: "a",
    p: part,
    more: 1
};
const n3 = typed;
at = 5;
console.log(q(n1), q(n2), q(n3));
const inner = {
    v: 1,
    get q () {
        return this.v;
    },
    up () {
        this.v++;
    }
};
const n4 = {
    t: "a",
    p: inner
};
inner.up();
console.log(q(n4));
