function boom(n) {
    if (n > 1) throw new Error("boom " + n);
    return n;
}
const table = {
    boom
};
const unrelated = new Proxy({
    a: 1
}, {});
function* from(x) {
    yield table.boom(x);
    yield 0;
}
const it = from(1);
console.log(it.next().value, unrelated.a);
const all = from(1);
console.log([
    ...all
].join());
class Numbers {
    *[Symbol.iterator]() {
        yield table.boom(1);
    }
}
console.log([
    ...new Numbers()
].join());
try {
    table.boom(2);
} catch (e) {
    console.log("caught", e.message);
}
