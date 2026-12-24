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
for (const v1 of Object.values(p3)){
    sum += v1 ?? 0;
}
console.log(sum);
for (const [k, v1] of Object.entries(o)){
    console.log(k, v1, typeof v1);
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
}).map(([k, v1])=>`${k}=${v1}`).join("&");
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
}).map(([k, v1])=>[
        k,
        v1 * 2
    ])));
const fs = {
    up: (s)=>s.toUpperCase(),
    low: (s)=>s.toLowerCase()
};
for (const f of Object.values(fs)){
    console.log(f("aB"));
}
function show(r) {
    return Object.entries(r).map(([k, v1])=>k + ":" + (Array.isArray(v1) ? v1.length : v1)).join(",");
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
console.log(Object.values(theme.sizes).some((v1)=>v1 > 1), Object.values(theme).length);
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
for (const v1 of Object.values(same)){
    v1.n++;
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
console.log(Object.values(nullable).filter((v1)=>v1 !== null));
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
const thrower = {
    a: 1,
    get b () {
        throw new Error("g");
    }
};
try {
    console.log(Object.values(thrower));
} catch (e) {
    console.log("caught");
}
try {
    console.log(Object.entries(thrower));
} catch (e) {
    console.log("caught", e instanceof Error && e.message);
}
function values() {
    return Object.values(thrower);
}
try {
    values();
} catch (e) {
    console.log("f", e instanceof Error);
}
try {
    console.log(Object.keys(thrower).map((k)=>k === "a" ? thrower.a : thrower.b));
} catch (e) {
    console.log("hand");
}
let reads = 0;
const accessors = {
    b: 1,
    get a () {
        reads++;
        return "g" + reads;
    },
    7: true,
    set w (v){
        reads = v;
    },
    get w () {
        return reads;
    }
};
console.log(Object.values(accessors), Object.entries(accessors), Object.keys(accessors));
const listed = Object.values(accessors);
console.log(listed.length, listed[0]);
const counter = {
    k: 1,
    inc () {
        this.k++;
        return this.k;
    }
};
console.log(Object.values(counter).length, Object.keys(counter));
const greeter = {
    k: 1,
    hi () {
        return "hi";
    }
};
for (const v1 of Object.values(greeter)){
    console.log(typeof v1 === "function" ? v1() : v1);
}
const written = {
    q: 1,
    set only (v){
        reads = v;
    }
};
console.log(Object.values(written));
class Hidden {
    x = 1;
    get y() {
        throw new Error("no");
    }
}
console.log(Object.values(new Hidden()));
