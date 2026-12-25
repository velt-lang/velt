function quiet() {
    console.log("quiet");
}
function twice(n) {
    return n * 2;
}
const louds = [
    ()=>{
        throw new Error("loud");
    }
];
const strict = [
    (n)=>{
        if (n > 1) throw new Error("strict " + n);
        return n;
    }
];
function call(f) {
    try {
        f();
    } catch (e) {
        console.log("caught", e.message);
    }
}
function id(x) {
    return x;
}
class Box {
    held;
    constructor(held){
        this.held = held;
    }
    get() {
        return this.held;
    }
}
call(louds[0]);
const a = {
    x: quiet,
    y: louds[0]
};
const byName = a;
call(byName.x);
call(byName.y);
for (const k of Object.keys(byName))call(byName[k]);
const nested = {
    fns: a,
    g: {
        twice
    }
};
call(nested.fns.x);
console.log(nested.g.twice(4));
call(id(quiet));
call(id(louds[0]));
console.log(id(twice)(3), id(strict[0])(1));
const maybe = id(quiet);
if (maybe) call(maybe);
console.log(id(undefined) === undefined);
call(new Box(quiet).get());
call(new Box(louds[0]).get());
console.log(new Box(twice).get()(5), new Box("text").get(), id(7));
try {
    console.log(id(strict[0])(2));
} catch (e) {
    console.log(e.message);
}
const p = new Proxy({
    x: quiet,
    y: louds[0]
}, {});
call(p.x);
call(p.y);
call(id(p.x));
