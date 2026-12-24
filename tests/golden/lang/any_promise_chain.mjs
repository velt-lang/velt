function check(x) {
    if (x < 0) {
        throw new RangeError("negative " + x);
    }
    return x;
}
const api = {
    load: async (x)=>check(x)
};
class Source {
    p;
    constructor(x){
        this.p = api.load(x);
    }
}
async function a(s) {
    return await s.p + 1;
}
class A {
    p;
    constructor(s){
        this.p = a(s);
    }
}
async function b(s) {
    return await s.p + 1;
}
class B {
    p;
    constructor(s){
        this.p = b(s);
    }
}
async function c(s) {
    return await s.p + 1;
}
class C {
    p;
    constructor(s){
        this.p = c(s);
    }
}
async function d(s) {
    return await s.p + 1;
}
class D {
    p;
    constructor(s){
        this.p = d(s);
    }
}
async function e(s) {
    return await s.p + 1;
}
class E {
    p;
    constructor(s){
        this.p = e(s);
    }
}
async function f(s) {
    return await s.p + 1;
}
class F {
    p;
    constructor(s){
        this.p = f(s);
    }
}
async function g(s) {
    return await s.p + 1;
}
class G {
    p;
    constructor(s){
        this.p = g(s);
    }
}
async function h(s) {
    return await s.p + 1;
}
class H {
    p;
    constructor(s){
        this.p = h(s);
    }
}
for (const x of [
    1,
    -1
]){
    try {
        const last = new H(new G(new F(new E(new D(new C(new B(new A(new Source(x)))))))));
        console.log(await last.p);
    } catch (err) {
        console.log("caught", err.name, err.message);
    }
}
