// Node twin of proxy_array_as_typed.velt: prints its .out.

const inner = [
    "a",
    "b"
];
const held = new Proxy(inner, {
    get (t, k) {
        return Reflect.get(t, k);
    }
});
console.log(held.length, Array.isArray(held));
const taken = held;
console.log(taken.length, taken[1]);
const target = {
    t: [
        "a",
        "b"
    ]
};
const outer = new Proxy(target, {
    get (t, k) {
        const v = Reflect.get(t, k);
        return typeof v === "object" ? new Proxy(v, {}) : v;
    }
});
console.log(outer.t.length, outer.t[1]);
for (const x of outer.t){
    console.log(x);
}
const log = [];
function traced(target) {
    return new Proxy(target, {
        get (t, k) {
            log.push(`get ${String(k)}`);
            return Reflect.get(t, k);
        },
        set (t, k, v) {
            log.push(`set ${String(k)}=${v}`);
            return Reflect.set(t, k, v);
        }
    });
}
const raw = [
    "a",
    "b"
];
const px = traced(raw);
const xs = px;
console.log(xs.length, xs[1], xs[0]);
xs[0] = "z";
console.log(raw[0], px[0]);
xs.push("c");
console.log(raw.length, JSON.stringify(raw));
for (const x of xs){
    console.log(x);
}
console.log(xs.map((x)=>x + "!").join(), xs.includes("c"), xs.indexOf("b"));
const back = xs;
console.log(back === px, Array.isArray(xs), Array.isArray(back));
raw.push("d");
console.log(xs.length, xs[3]);
console.log([
    ...xs
].length, xs.slice(1).join("-"));
xs.pop();
console.log(raw.length);
xs.length = 1;
console.log(raw.length, xs.join());
console.log(log.some((l)=>l === "set 0=z"), log.filter((l)=>l.startsWith("set")).length > 1);
const two = new Proxy(traced([
    1,
    2,
    3
]), {});
const ns = two;
console.log(ns.length, ns.reduce((a, b)=>a + b, 0));
const pair = traced([
    "k",
    5
]);
const [k, n] = pair;
console.log(k, n);
for (const x of two){
    console.log(x);
}
function plain(t) {
    return new Proxy(t, {
        get (o, k) {
            return Reflect.get(o, k);
        }
    });
}
const items = plain([
    {
        id: 1,
        name: "x"
    },
    {
        id: 2
    }
]);
console.log(items.map((i)=>i.id + (i.name ?? "-")).join());
items[0].id = 9;
console.log(items[0].id, items.find((i)=>i.id === 2)?.id, items.length);
const u = plain([
    "q"
]);
console.log(Array.isArray(u) ? u.length : u);
const nested = plain([
    plain([
        1,
        2
    ]),
    [
        3
    ]
]);
console.log(nested[0][1], nested.map((r)=>r.length).join(), nested[0].length);
const opt = plain({
    list: plain([
        "m",
        "n"
    ])
});
console.log(opt.list?.length, opt.list.join("+"), [
    ...opt.list,
    "o"
].length);
const [d1, d2] = plain([
    "d1",
    "d2"
]);
console.log(d1, d2);
const sorted = plain([
    3,
    1,
    2
]);
sorted.sort((a, b)=>a - b);
console.log(sorted.join(), sorted.reverse().join(), sorted.splice(1, 1).join(), sorted.join());
function sum(ns) {
    let t = 0;
    for (const n of ns){
        t += n;
    }
    return t;
}
console.log(sum(plain([
    4,
    5
])), Math.max(...plain([
    7,
    8
])));
const same1 = plain([
    "s"
]);
const h = same1;
const same2 = h;
console.log(same1 === same2);
const gen = plain([
    "e"
]).concat([
    "f"
]).length;
console.log(gen, JSON.stringify(items), JSON.stringify({
    u,
    sorted
}));
let calls = 0;
const frozen = new Proxy([], {
    get (t, k) {
        calls++;
        return k === "length" ? 2 : k === "0" ? "first" : k === "1" ? "second" : Reflect.get(t, k);
    }
});
console.log(frozen.length, frozen[0], frozen[1], calls > 0);
const letters = [];
for(let i = 0; i < 50; i++){
    letters.push(`l${i}`);
}
log.length = 0;
const names = traced(letters);
console.log(names[49], names[7], log.filter((l)=>l !== "get length").join(", "));
log.length = 0;
names.push("last");
names.push("more", "still");
console.log(log.filter((l)=>l.startsWith("set") && !l.startsWith("set length")).join(", "));
console.log(log.includes("set length=51"), log.includes("set length=53"), letters.length);
console.log(names[50], names[0], names.length);
