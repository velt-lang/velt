class TrapError extends Error {
}
let failing = "none";
const list = new Proxy([
    1,
    2,
    3
], {
    get (t, k, r) {
        if (k === failing) {
            throw new TrapError("trap " + String(k));
        }
        return Reflect.get(t, k, r);
    }
});
function doubled(bad) {
    return new Set([
        1,
        2,
        3
    ]).values().map((v)=>{
        if (v === bad) {
            throw new RangeError("callback " + v);
        }
        return v * 2;
    });
}
function sum(x) {
    const own = [
        "sum"
    ];
    try {
        for (const v of x){
            own.push("" + v);
        }
        return own.join(" ");
    } catch (e) {
        own.push(e.message, String(e instanceof TrapError));
        return own.join(" ");
    } finally{
        console.log("finally", own.length);
    }
}
for (const at of [
    "none",
    "length",
    "0",
    "2"
]){
    failing = at;
    console.log(sum(list));
}
failing = "1";
console.log(sum(doubled(0)), "|", sum(doubled(1)), "|", sum(doubled(3)));
function first(x, want) {
    for (const v of x){
        if (v === want) {
            return v;
        }
    }
    return -1;
}
async function later(x) {
    let n = 0;
    for (const v of x){
        await null;
        n += v;
    }
    return n;
}
function* each(x) {
    try {
        for (const v of x){
            yield "v" + v;
        }
    } catch (e) {
        yield e.name;
    }
}
for (const x of [
    list,
    doubled(2)
]){
    try {
        console.log(first(x, 9));
    } catch (e) {
        console.log("first", e.message);
    }
}
console.log(first(list, 1), first(doubled(2), 2));
for (const x of [
    list,
    doubled(2),
    [
        4,
        5
    ]
]){
    try {
        console.log(await later(x));
    } catch (e) {
        console.log("later", e.message);
    }
}
console.log([
    ...each(list)
].join(), [
    ...each(doubled(3))
].join(), [
    ...each([
        6
    ])
].join());
try {
    console.log([
        ...doubled(2)
    ]);
} catch (e) {
    console.log("spread", e.message);
}
