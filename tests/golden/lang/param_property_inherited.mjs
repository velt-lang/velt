class X extends Error {
    message;
    code;
    constructor(message, code){
        super("other"), this.message = message, this.code = code;
    }
}
const x = new X("hi", 3);
const xe = x;
console.log(x.message, xe.message, x.code, String(x));
class A {
    n;
    tag;
    constructor(n, tag = "a"){
        this.n = n;
        this.tag = tag;
        this.n += 1;
    }
    show() {
        return `${this.n} ${this.tag}`;
    }
}
class B extends A {
    n;
    tag;
    constructor(n, tag){
        super(n * 10, "base"), this.n = n, this.tag = tag;
    }
}
const b = new B(3, "own");
const a = b;
console.log(b.n, a.n, b.show(), a.tag);
class C extends B {
    constructor(){
        super(7, "c");
    }
}
console.log(new C().show());
class L {
    items;
    constructor(items){
        this.items = items;
    }
    size() {
        return this.items.length;
    }
}
class M extends L {
    items;
    constructor(items){
        super([]), this.items = items;
    }
}
const m = new M([
    "p",
    "q"
]);
console.log(m.size(), m.items);
class Own extends Error {
    message;
    code;
    constructor(message, code = 1){
        super("base"), this.message = message, this.code = code;
    }
}
const own = new Own("own");
console.log(own.message, own.code, String(own), own instanceof Error);
class YY extends Own {
    constructor(){
        super("y");
    }
    get shown() {
        return this.message + this.code;
    }
}
console.log(new YY().shown, new YY().message);
let caught = "";
try {
    throw new Own("thrown");
} catch (e) {
    if (e instanceof Own) {
        caught = e.message;
    }
}
console.log(caught);
