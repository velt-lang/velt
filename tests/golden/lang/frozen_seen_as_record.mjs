const f = Object.freeze({
    a: 1,
    b: "x"
});
const r = f;
console.log(Object.isFrozen(r), Object.isFrozen(f), Object.isSealed(r), Object.isExtensible(r));
try {
    r.a = 5;
    console.log("written");
} catch (e) {
    console.log(e.message);
}
const n = {
    a: 1,
    inner: Object.freeze({
        z: 1
    })
};
const rn = n;
console.log(Object.isFrozen(rn), Object.isSealed(rn), Object.isExtensible(rn));
const p = {
    a: 1
};
const rp = p;
console.log(Object.isFrozen(rp));
Object.freeze(p);
console.log(Object.isFrozen(rp), Object.isFrozen(p));
const plain = {
    a: 1
};
console.log(Object.isFrozen(plain), Object.isExtensible(plain), Object.isFrozen({
    q: 1
}));
const xs = Object.freeze([
    1,
    2
]);
const rx = xs;
console.log(Object.isFrozen(rx));
function make() {
    console.log("made");
    return Object.freeze({
        k: 1
    });
}
console.log(Object.isFrozen(make()));
