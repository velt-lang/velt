// Node twin of extra_keys_values_unfit.velt.
const a = {
    y: 1,
    z: "zz",
    s: [
        1,
        2
    ],
    n: 5
};
const d = a;
for (const [k] of Object.entries(d)){
    console.log(k);
}
let sum = 0;
for (const [k, v] of Object.entries(d)){
    if (k === "y" || k === "n") {
        sum += v;
    }
}
console.log(sum);
console.log(Object.entries(d).length, Object.entries(d));
console.log(Object.entries(d).filter(([k])=>k !== "s"));
console.log(Object.entries(d).map(([k])=>k).join(), Object.entries(d).some(([k])=>k === "s"));
const list = Object.entries(d);
for (const e of list){
    const [k, v] = e;
    e[1] = "changed";
    if (k !== "s") {
        console.log(k, v, e[1]);
    }
}
console.log(list);
const other = Object.entries(d);
const [first, , , last] = other;
const [k1, v1] = first;
const [k2, v2] = last;
other.sort(([p], [q])=>p < q ? -1 : 1);
other.splice(0, 2);
console.log(k1, v1, k2, v2, other.map(([k])=>k).join());
async function later() {
    for (const [k, v] of Object.entries(d)){
        await Promise.resolve();
        if (k !== "s") {
            await Promise.resolve();
            console.log("later", k, v);
        }
    }
}
await later();
const r = {
    a: {
        x: 1
    },
    b: {
        x: 2
    },
    c: "no"
};
const p = r;
for (const [k, v] of Object.entries(p)){
    if (k !== "c") {
        v.x += 10;
    }
}
console.log(r);
const shown = [];
for (const [k, v] of Object.entries(d)){
    if (k !== "s") {
        shown.push(()=>`${k}=${v}`);
    }
}
console.log(shown.map((f)=>f()).join());
function* names() {
    for (const [k, v] of Object.entries(p)){
        yield k;
        if (k === "a") {
            yield `${v.x}`;
        }
    }
}
console.log([
    ...names()
].join());
const late = [];
for (const [k, v] of Object.entries(d)){
    late.push(()=>{
        if (k !== "s") {
            console.log("held", k, v);
        }
    });
}
late.forEach((f)=>f());
const xs = Object.entries(p).map(([k, v])=>()=>k === "c" ? 0 : v.x);
console.log(xs.map((f)=>f()).join());
const some = {
    y: [
        1,
        2
    ],
    w: 2,
    s: "str"
};
const arrays = some;
const waits = [];
for (const [k, v] of Object.entries(arrays)){
    waits.push(async ()=>{
        await Promise.resolve();
        return k === "s" ? k : `${k}${typeof v}${v}`;
    });
}
for (const w of waits){
    console.log(await w());
}
const kind = (v)=>typeof v;
for (const [k, v] of Object.entries(arrays)){
    if (k !== "s") {
        console.log(k, kind(v));
    }
    if (k === "y") {
        v.push(3);
    }
}
console.log(some);
for (let [k, v] of Object.entries(d).filter(([k])=>k === "y")){
    const set = ()=>{
        v = 5;
    };
    set();
    console.log(k, v);
}
for (let [k, v] of Object.entries(d)){
    if (k === "y" || k === "n") {
        v = v + 1;
        console.log(k, v);
    } else if (k === "s") {
        v = "new";
        console.log(k, v);
    }
}
const ns = {
    y: 1,
    s: "str"
};
const numbers = ns;
for (let [k, v] of Object.entries(numbers)){
    if (k === "y") {
        v++;
        console.log(k, v);
    }
}
let count = 0;
for (const v of Object.values(numbers)){
    count++;
}
for (const e of Object.entries(numbers)){
    count++;
}
for (const v of Object.values(numbers)){
    if (count > 4) {
        break;
    }
    count += 10;
}
console.log(count);
async function counted() {
    let n = 0;
    for (const v of Object.values(numbers)){
        await Promise.resolve();
        n++;
    }
    return n;
}
console.log(await counted());
