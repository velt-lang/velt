const EMPTY = {
    get () {
        return null;
    },
    on (f) {}
};
function num(v) {
    return {
        get: ()=>v,
        on (f) {
            f(v);
        }
    };
}
function pick(isEmpty) {
    const c = isEmpty ? EMPTY : num(5);
    return c;
}
function kcip(full) {
    const c = full ? num(6) : EMPTY;
    return c;
}
for (const b of [
    true,
    false
]){
    pick(b).on((v)=>console.log("on", v));
    kcip(b).on((v)=>console.log("on", v));
    console.log(pick(b).get(), kcip(b).get());
}
const xs = [
    EMPTY,
    num(7)
];
for (const x of xs){
    console.log(x.get());
    x.on((v)=>console.log(v));
}
const zs = [
    num(8),
    EMPTY
];
for (const x of zs){
    console.log(x.get());
    x.on((v)=>console.log(v));
}
function make(v) {
    return v === null ? EMPTY : {
        get: ()=>v,
        on (f) {
            f(v);
        }
    };
}
make(4).on((v)=>console.log(v));
make(null).on((v)=>console.log(v));
function sw(n) {
    let c = EMPTY;
    if (n > 0) {
        c = num(n);
    }
    return c;
}
sw(1).on((v)=>console.log(v));
console.log(sw(0).get());
const isE = [
    1
].length > 5;
const c2 = isE ? EMPTY : num(5);
console.log(c2.get());
c2.on((v)=>console.log("c2", v));
const c3 = isE ? num(5) : EMPTY;
console.log(c3.get());
c3.on((v)=>console.log("c3", v));
