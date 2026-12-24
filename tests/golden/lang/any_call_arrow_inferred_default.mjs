const log = [];
function side(v) {
    log.push("side" + v);
    return v;
}
const add = (x, y = 2)=>x + y;
console.log(add(1), add(1, 5), add(1, undefined));
const held = (x, y = 2, ...z)=>x + y + z.length;
const rest = held;
console.log(rest(1), rest(1, 5, 6), rest(1, undefined, 6, 7), held(1), held(1, 3));
function run(f) {
    console.log(f(1), f(1, undefined));
}
run((x, s = "d")=>x + s);
run(function(x, on = true) {
    return on ? x : -x;
});
run((x, xs = [
    1,
    2,
    3
])=>x + xs.length);
run((x, o = {
    a: 4,
    b: "b"
})=>o.b + (x + o.a));
run((x, f = ()=>5)=>x + f());
const both = {
    plain: (a = 1, b = "b")=>b + a,
    nested: {
        deep: [
            (k = side(7))=>k
        ]
    }
};
console.log(both.plain(), both.plain(3), both.plain(undefined, "c"));
console.log(both.nested.deep[0](8), log.length, both.nested.deep[0](), log.join());
let late = 1;
late = (x = 3)=>x;
console.log(late(), late(undefined), late(4));
const curried = ()=>(a = "q")=>(b = 1)=>a + b;
console.log(curried()()(), curried()("zz")(9));
const slow = async (x, y = 2)=>x + y;
console.log(await slow(1), await slow(1, 1));
const known = (x, y = 2, s = "s")=>s + (x + y);
console.log(known(1), known(1, 3), known(1, undefined, "t"), known(1, 3, "u"));
const typed = known;
console.log(typed(1), typed(1, 9), [
    1,
    2
].map((x)=>known(x)).join());
const scale = (xs, by = 10)=>xs.map((x)=>x * by);
console.log(scale([
    1,
    2
]), scale([
    1,
    2
], 3));
const same = [
    (x, k = 2)=>x * k,
    (x, k = 3)=>x * k,
    (x)=>x
];
const anys = [
    same[0],
    same[1]
];
console.log(anys[0](1), anys[1](1), anys[1](1, undefined), anys[0](1, 9));
const captured = (d)=>(x, k = 9)=>x * k + d;
console.log(captured(1)(1), captured(2)(2), captured(3)(1, 1));
function pick() {
    return 7;
}
const maybe = (x = pick())=>x;
const written = (x = pick())=>x;
console.log(maybe(), maybe(undefined), maybe(null), maybe(2), written(), written(null));
function fails() {
    throw new Error("no default");
}
const failing = (x = fails())=>x;
try {
    console.log(failing(3));
    console.log(failing());
} catch (e) {
    console.log("caught", e.message);
}
