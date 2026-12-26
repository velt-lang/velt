// Node twin of any_frozen_array_reflect.velt: prints any_frozen_array_reflect.out.
const ro = Object.freeze({
    a: 1,
    list: Object.freeze([
        3,
        1,
        2
    ])
});
try {
    console.log(Reflect.set(ro.list, 0, 5), Reflect.set(ro.list, "length", 0), Reflect.set(ro, "a", 2));
} catch (e) {
    console.log("threw", e.message);
}
const free = [
    1,
    2
];
console.log(Reflect.set(free, 0, 5), free.join());
const p = new Proxy(ro.list, {});
try {
    p.push(1);
    console.log("no");
} catch (e) {
    console.log(e instanceof TypeError);
}
try {
    p[0] = 1;
    console.log("no");
} catch (e) {
    console.log(e instanceof TypeError);
}
console.log(ro.list.join(), p.length);
