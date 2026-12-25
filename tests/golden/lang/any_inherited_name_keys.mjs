const names = [
    "constructor",
    "toString",
    "toLocaleString",
    "valueOf",
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "__proto__",
    "__defineGetter__",
    "__defineSetter__",
    "__lookupGetter__",
    "__lookupSetter__"
];
function made(values) {
    return Object.fromEntries(names.map((n, i)=>[
            n,
            values[i % values.length]
        ]));
}
const all = made([
    1,
    "two",
    {
        x: 3
    },
    undefined,
    null
]);
for (const n of names){
    console.log(n, all[n], n in all, Object.hasOwn(all, n));
}
console.log(all.constructor, all.valueOf, all.toLocaleString.x);
console.log(Object.values(all).length, Object.entries(all).length);
const copy = {
    ...all,
    more: true
};
console.log(Object.keys(copy).join() === [
    ...names,
    "more"
].join(), copy["__proto__"], copy.toString);
const { constructor: c, ...rest } = all;
console.log(c, Object.keys(rest).length, rest["valueOf"]);
console.log(all);
const calls = Object.fromEntries([
    [
        "toString",
        (n)=>"called " + n
    ]
]);
console.log(calls.toString(4));
console.log(delete copy["constructor"], Object.hasOwn(copy, "constructor"), "constructor" in copy);
const bare = Object.create(null);
console.log(names.map((n)=>bare[n] === undefined).join());
bare.constructor = "own";
bare["__proto__"] = 5;
console.log(bare.constructor, bare["__proto__"], Object.keys(bare));
class P {
    n = 1;
}
const targets = [
    new P(),
    {
        a: 1
    },
    [
        1,
        2
    ]
];
for (const t of targets){
    for (const v of [
        5,
        "text",
        true,
        undefined
    ]){
        t["__proto__"] = v;
    }
    console.log(Object.keys(t).join(), Object.hasOwn(t, "__proto__"));
}
function read(o, keys) {
    const out = [];
    for (const k of keys){
        try {
            const v = o[k];
            out.push(typeof v);
        } catch (e) {
            out.push("caught");
        }
    }
    return out.join();
}
console.log(read(all, [
    "constructor",
    "toString",
    "none"
]), read(bare, [
    "__proto__",
    "none"
]));
const entries = [
    [
        "first key of the object",
        "a text of some length"
    ],
    [
        "__proto__",
        {
            inner: "another text of some length"
        }
    ],
    [
        "last",
        [
            1,
            2,
            3
        ]
    ]
];
const long = Object.fromEntries(entries);
console.log(long);
console.log([
    Object.fromEntries([
        [
            "__proto__",
            1
        ]
    ])
]);
