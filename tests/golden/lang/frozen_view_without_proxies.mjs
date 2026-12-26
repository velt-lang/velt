// Node twin of frozen_view_without_proxies.velt: prints its .out.

const frozen = Object.freeze({
    name: "a",
    n: 1
});
const held = frozen;
function rename(x) {
    x.name = "b";
}
rename({
    name: "c"
});
const v = held;
console.log(v.name, held.n);
v.name = "z";
console.log(held.n, frozen.name, v.name);
