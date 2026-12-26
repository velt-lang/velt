// Node twin of entries_pairs_freed.velt.
const size = ([k, v])=>v.n + k.length;
function objects(n) {
    const a = {
        y: {
            n
        },
        text: "not a key of the type"
    };
    const d = a;
    let t = 0;
    Object.entries(d).forEach(([k, v])=>{
        if (k === "y") {
            t += v.n;
        }
    });
    t += Object.entries(d).filter(([k])=>k === "y").reduce((s, [k, v])=>s + v.n + v.n, 0);
    t += Object.entries(d).filter(([k])=>k === "y").map(([k, v])=>v)[0].n;
    const [k, v] = Object.entries(d)[0];
    t += v.n + k.length;
    const pair = Object.entries(d)[0];
    t += size(pair) + size(pair);
    const [, again] = pair;
    const other = again;
    t += other.n + again.n;
    for (const [name, value] of Object.entries(d)){
        if (name === "y") {
            t += value.n;
        }
    }
    return t;
}
function arrays(n) {
    const a = {
        y: [
            n,
            2
        ]
    };
    const d = a;
    let t = 0;
    Object.entries(d).forEach(([k, v])=>{
        t += v.length + v[0];
    });
    const [, v] = Object.entries(d)[0];
    v.push(3);
    const kept = [
        v,
        v
    ];
    return t + kept.length + d.y.length;
}
function unions(n) {
    const a = {
        y: {
            n
        },
        s: `text ${n}`,
        w: [
            n
        ],
        extra: true
    };
    const d = a;
    const out = [];
    Object.entries(d).forEach(([k, v])=>{
        if (k === "extra") {
            return;
        }
        out.push(k + (typeof v === "string" ? v : Array.isArray(v) ? v.join() : `${v.n}`));
    });
    return out.join(";");
}
let total = 0;
for(let i = 0; i < 20; i++){
    total += objects(i) + arrays(i);
}
console.log(total, unions(7), unions(8));
