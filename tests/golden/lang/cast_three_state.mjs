const value = (k) => (k === 0 ? null : k === 1 ? undefined : 7);
const mixed = (k) => (k === 0 ? null : k === 1 ? undefined : k === 2 ? "s" : 7);
const text = (k) => (k === 0 ? null : k === 1 ? undefined : "t" + k);
const list = (k) => (k === 0 ? null : k === 1 ? undefined : [k]);
function param(x) {
    return x;
}
console.log(value(2), value(2), value(0));
console.log(value(2), value(1));
console.log(value(0), value(1), value(0), value(1));
console.log(text(2), text(3), text(0), text(1));
console.log(list(2).length, list(3)?.length, list(1));
console.log(mixed(2), mixed(2), mixed(0), mixed(3));
console.log(param(value(2)), param("a"), param(text(4)), param(list(5)));
console.log(param(null), param(null), param(undefined));
const kept = text(6);
console.log(kept.length, kept);
