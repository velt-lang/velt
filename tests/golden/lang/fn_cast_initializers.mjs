function check(x) {
    if (x > 1) {
        throw new RangeError("r" + x);
    }
    return x;
}
function show(x) {
    return "<" + String(x) + ">";
}
function attempt(f) {
    try {
        console.log(f());
    } catch (e) {
        console.log(e instanceof RangeError, String(e));
    }
}
class Point {
    x = 7;
}
class Fields {
    before = "b" + 1;
    unknown = check;
    any = check;
    list = [
        check,
        check
    ];
    record = {
        a: check
    };
    #hidden = check;
    arrow = (x)=>x * 2;
    make = ()=>new Point();
    after = "a" + 2;
    hidden(x) {
        return this.#hidden(x);
    }
}
class Derived extends Fields {
    own = check;
}
class Box {
    value;
    text = show;
    check = check;
    constructor(value){
        this.value = value;
    }
    shown() {
        return this.text(this.value);
    }
}
class Outer {
    inner = new Fields();
    again = ()=>new Fields();
}
const constant = check;
const maker = ()=>new Point();
function byDefault(n, f = check) {
    const label = "n" + n;
    return label + f(n);
}
function generic(x, f = show) {
    const parts = [
        f(x),
        f(x)
    ];
    return parts.join("");
}
class Methods {
    run(n, f = check) {
        const twice = [
            n,
            n
        ];
        return f(twice[0]) + twice.length;
    }
}
function main() {
    const label = "l" + 1;
    const numbers = [
        1,
        2,
        3
    ];
    const f = new Fields();
    attempt(()=>f.unknown(1));
    attempt(()=>f.unknown(2));
    attempt(()=>f.any(3));
    attempt(()=>f.list[0](4));
    attempt(()=>f.list[1](5));
    attempt(()=>f.record["a"](6));
    attempt(()=>f.hidden(7));
    console.log(f.arrow(4), f.make !== null ? f.make().x : 0, f.before, f.after);
    const d = new Derived();
    attempt(()=>d.own(8));
    attempt(()=>d.unknown(9));
    const b = new Box("s");
    console.log(b.shown(), new Box(5).shown());
    attempt(()=>b.check(10));
    const o = new Outer();
    attempt(()=>o.inner.unknown(11));
    attempt(()=>o.again().any(12));
    const many = [];
    for(let i = 0; i < 3; i++){
        many.push(new Fields());
    }
    console.log(many.map((m)=>m.unknown(1) + m.arrow(2)));
    attempt(()=>constant(13));
    console.log(maker().x);
    attempt(()=>byDefault(1));
    attempt(()=>byDefault(14));
    console.log(generic(1), generic("t"), generic(true));
    const m = new Methods();
    attempt(()=>m.run(1));
    attempt(()=>m.run(15));
    console.log(label, numbers);
}
main();
