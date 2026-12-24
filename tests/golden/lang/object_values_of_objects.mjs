const o = {
    b: 1,
    a: "x",
    c: true
};
console.log(Object.values(o), Object.entries(o));
const p = {
    y: 2,
    x: 1
};
const p3 = {
    x: 1,
    y: 2,
    z: 3
};
console.log(Object.values(p), Object.entries(p), Object.values(p3));
let sum = 0;
for (const v of Object.values(p3)){
    sum += v ?? 0;
}
console.log(sum);
for (const [k, v] of Object.entries(o)){
    console.log(k, v, typeof v);
}
class C {
    n = 1;
    s = "s";
}
console.log(Object.values(new C()), Object.entries(new C()));
const i = {
    q: 4,
    r: "r"
};
console.log(Object.values(i), Object.entries(i).length);
console.log(Object.values({
    a: 1,
    b: "x"
}), Object.entries({
    a: 1,
    b: 2,
    c: true
}));
let calls = 0;
function mk() {
    calls++;
    return {
        one: 1,
        two: 2
    };
}
console.log(Object.values(mk()).reduce((a, b)=>a + b, 0), calls);
const num = Object.entries({
    x: 1,
    y: 2
}).map(([k, v])=>`${k}=${v}`).join("&");
console.log(num);
const nums = Object.values(mk());
console.log(nums, Math.max(...Object.values(mk())));
console.log(Object.values({
    10: "ten",
    9: "nine",
    z: "z"
}));
const cfg = {
    retry: 3,
    name: "n",
    nested: {
        d: 1
    }
};
console.log(Object.values(cfg).length, Object.fromEntries(Object.entries({
    a: 1,
    b: 2
}).map(([k, v])=>[
        k,
        v * 2
    ])));
const fs = {
    up: (s)=>s.toUpperCase(),
    low: (s)=>s.toLowerCase()
};
for (const f of Object.values(fs)){
    console.log(f("aB"));
}
function show(r) {
    return Object.entries(r).map(([k, v])=>k + ":" + (Array.isArray(v) ? v.length : v)).join(",");
}
console.log(show({
    id: 1,
    name: "n",
    tags: [
        "a",
        "b"
    ]
}));
const theme = {
    colors: {
        red: "#f00",
        blue: "#00f"
    },
    sizes: {
        s: 1,
        m: 2
    }
};
for (const [name, hex] of Object.entries(theme.colors)){
    console.log(name, hex.toUpperCase());
}
console.log(Object.values(theme.sizes).some((v)=>v > 1), Object.values(theme).length);
class Holder {
    data = {
        a: [
            1
        ],
        b: [
            2,
            3
        ]
    };
    total() {
        return Object.values(this.data).flat().length;
    }
}
console.log(new Holder().total());
const same = {
    a: {
        n: 1
    },
    b: {
        n: 2
    }
};
for (const v of Object.values(same)){
    v.n++;
}
console.log(same);
const frozen = Object.freeze({
    k: 1,
    l: 2
});
console.log(Object.values(frozen));
const nullable = {
    a: null,
    b: "b"
};
console.log(Object.values(nullable).filter((v)=>v !== null));
async function f() {
    return {
        ok: true,
        n: 1
    };
}
console.log(Object.values(await f()));
const pt = {
    x: 1.5,
    y: 2
};
console.log(Object.values(pt), Object.entries(pt));
