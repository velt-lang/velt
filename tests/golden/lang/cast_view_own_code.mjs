// The Node twin of cast_view_own_code.velt: the same program without types.
function never(o) {
    const r = o;
    r.x = "text";
}
if (process.argv.length > 100) {
    never({
        x: 1,
        z: "a",
        more: 1
    });
}
class Button {
    x = 1;
    z = "a";
    n = 0;
    show = ()=>this.z;
    add = ()=>++this.n;
}
class Sub extends Button {
    more = 1;
}
for (const t of [
    new Button(),
    new Sub()
]){
    t.z = "arrow";
    t.add();
    console.log(t.show(), t.n);
}
function make() {
    return new Button();
}
const made = make();
made.z = "made";
console.log(made.show());
class Kid {
    up;
    constructor(up){
        this.up = up;
    }
}
class Parent {
    x = 1;
    z = "a";
    kid = new Kid(this);
}
const p = new Parent();
p.z = "parent";
console.log(p.kid.up.z);
const all = [];
function list(l) {
    return all.push(l);
}
class Listed {
    x = 1;
    z = "a";
    id = list(this);
}
const l = new Listed();
l.z = "listed";
console.log(all[0].z);
class Accessors {
    x = 1;
    z = "a";
    more = 1;
    get v() {
        return this.z;
    }
    set v(s) {
        this.z = s;
    }
}
const a = new Accessors();
a.z = "get";
console.log(a.v);
a.v = "set";
console.log(a.z);
const o = new Accessors();
const t = o;
t.v = "other";
console.log(o.z);
class Text {
    x = 1;
    z = "a";
    more = 1;
    toString() {
        return `text ${this.z}`;
    }
    toJSON() {
        return `json ${this.z}`;
    }
}
const s = new Text();
s.z = "w";
console.log(`${s}`, JSON.stringify(s));
class Inner {
    n = 1;
    q = 2;
    twice = ()=>this.n * 2;
}
class Outer {
    x = 1;
    z = "a";
    i = new Inner();
}
const h = new Outer();
h.i.n = 5;
console.log(h.i.twice());
// A constructor puts an object in the field that others have.
const shared = { n: 1, q: 2 };
class Given {
  x = 1;
  z = "a";
  i = { n: 0, q: 0 };
  constructor() {
    this.i = shared;
  }
}
const g = new Given();
g.i.n = 7;
console.log(shared.n);

class Plain {
    x = 1;
    z = "a";
    w = this.x + 1;
    more = 1;
    unused() {
        return this.z;
    }
}
const q = new Plain();
q.x = "any";
q.z = "plain";
console.log(q.x, q.z, q.w);
