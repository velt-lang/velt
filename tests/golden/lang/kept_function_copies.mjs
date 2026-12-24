// The program of kept_function_copies.velt, without its types.
const kept = [];
const reg = (h)=>{
    kept.push(h);
    return ()=>kept.indexOf(h);
};
const big = {
    t: "x".repeat(20)
};
let hits = 0;
async function caller(i) {
    const at = reg((s)=>{
        hits += s.length + big.t.length + i;
    });
    await null;
    return at();
}
console.log(await caller(1), await caller(2));
for (const k of kept){
    k("ab");
}
console.log(hits);
const later = async (h)=>{
    kept.push(h);
    await null;
    kept.push(h);
    return kept[kept.length - 1] === kept[kept.length - 2] && kept[kept.length - 1] === h;
};
async function c2() {
    return await later((s)=>{
        hits += s.length;
    });
}
console.log(await c2());
const boom = (h)=>{
    kept.push(h);
    throw new Error("after " + (kept[kept.length - 1] === h));
};
for(let i = 0; i < 3; i++){
    try {
        boom((s)=>{
            hits += i + s.length;
        });
    } catch (e) {
        console.log(e.message);
    }
}
const n0 = kept.length;
kept[n0 - 1]("z");
kept[n0 - 2]("z");
console.log(hits, n0);
const cond = (h, keep)=>{
    if (keep) {
        kept.push(h);
    }
    return keep ? kept.includes(h) : kept.includes(h);
};
for(let i = 0; i < 4; i++){
    console.log(cond((s)=>{
        hits += i;
    }, i % 2 === 0));
}
function* gen() {
    const at = reg((s)=>{
        hits++;
    });
    yield at();
    yield at();
}
console.log([
    ...gen()
]);
const nested = (h)=>{
    const inner = (g)=>{
        kept.push(g);
        return kept[kept.length - 1] === h;
    };
    return inner(h) && inner((s)=>h(s)) === false;
};
console.log(nested((s)=>{
    hits++;
}));
const drop = (h)=>{
    kept.push(h);
    kept.pop();
    kept.push(h);
    return kept[kept.length - 1] === h;
};
console.log(drop((s)=>{
    hits++;
}));
kept[kept.length - 1]("q");
const m = new Map();
const mk = (h)=>{
    m.set(h, "v");
    m.delete(h);
    m.set(h, "w");
    return m.get(h);
};
console.log(mk((s)=>{}), m.size);
let r = 0;
const re = (h, d)=>{
    kept.push(h);
    if (d === 0) {
        return kept.lastIndexOf(h) === kept.length - 1;
    }
    return re(h, d - 1) && kept.filter((x)=>x === h).length === 4;
};
console.log(re((s)=>{
    r++;
}, 3));
console.log(hits);
const apply = (f, x)=>f(x);
let sum = 0;
for(let i = 0; i < 1000; i++){
    sum += apply((v)=>v + i, 1);
}
console.log(sum);
