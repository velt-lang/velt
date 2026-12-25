// Node twin of entries_names_in_arrows.velt.
const a = {
    y: 1,
    w: 2
};
const d = a;
function two(p, q) {
    return p * 10 + q;
}
const fs = [];
for (const [k, v] of Object.entries(d)){
    console.log(two(v, v), k);
    const x = v;
    const y = v;
    fs.push(()=>x + y);
    for(let i = 0; i < 2; i++){
        fs.push(()=>v + i);
    }
    console.log(v, x, y);
}
function* gen() {
    for (const [k, v] of Object.entries(d)){
        yield v;
        const f = ()=>v + 1;
        yield f();
        yield v;
    }
}
console.log([
    ...gen()
].join());
async function run() {
    for (const [k, v] of Object.entries(d)){
        const f = async ()=>{
            await Promise.resolve();
            return v;
        };
        const g = ()=>()=>v;
        console.log(await f(), await f(), v, g()(), v);
        await Promise.resolve();
        console.log(v);
    }
}
await run();
Object.entries(d).forEach(([k, v])=>{
    const h = ()=>v;
    console.log(h(), v, h());
    setTimeout(()=>console.log("t", v), 0);
    setTimeout(()=>console.log("u", v), 0);
});
console.log(fs.map((f)=>f()).join());
const os = Object.entries(d).map(([k, v])=>({
        k,
        get: ()=>v,
        v,
        twice: ()=>v * 2
    }));
console.log(os.map((o)=>o.get() + o.twice() + o.v).join());
const sa = {
    a: "x",
    b: "yy"
};
const s = sa;
const ss = [];
for (const [k, v] of Object.entries(s)){
    ss.push(()=>v);
    ss.push(()=>v + k);
    console.log(v, v.length, `${v}${v}`);
}
console.log(ss.map((f)=>f()).join());
const p = {
    p: 3,
    q: 4
};
const nested = [];
for (const [k, v] of Object.entries(p)){
    fs.push(()=>v + 1, ()=>v * 2);
    const g = ()=>()=>v;
    nested.push(g()(), v);
    console.log(k, v);
}
console.log(nested.join(), fs.length, fs.map((f)=>f()).join());
function held(n) {
    const o = {
        a: {
            n
        },
        s: `a text of its own, number ${n}`
    };
    const out = [];
    for (const [k, v] of Object.entries(o)){
        out.push(()=>v);
        const w = v;
        out.push(()=>k === "a" ? w : v);
        console.log(k, v, w);
    }
    return out;
}
console.log(held(1).map((f)=>f()), held(2).map((f)=>f()).length);
