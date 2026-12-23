// check: no leaks
// A variable that holds a tuple and is given another one, by the body, a closure in it or a loop,
// lets go of each it held once, and never of one its caller lent (#5643).

let c = 0;
const next = ()=>[
        ++c,
        0
    ];
function last(best) {
    const take = ()=>{
        best = next();
    };
    take();
    return best[0];
}
function most(ps, best) {
    ps.forEach((p)=>{
        if (p[0] > best[0]) {
            best = p;
        }
    });
    best[1]++;
    return best;
}
class M {
    m(best) {
        const take = ()=>{
            const t2 = ()=>{
                best = next();
            };
            t2();
        };
        take();
        take();
        return best[0];
    }
}
const keep = [];
const o = {
    a: [
        2,
        4
    ]
};
function f(p) {
    keep.push(()=>p[0]);
    p = o.a;
    return p;
}
function f2(p) {
    keep.push(()=>p[0]);
    p = [
        p[1],
        p[0]
    ];
    return p;
}
async function af(p) {
    keep.push(()=>p[0]);
    await null;
    p = o.a;
    return p;
}
async function ag(p) {
    const h = ()=>{
        p = next();
    };
    await null;
    h();
    await null;
    return p;
}
async function ah(p) {
    const h = ()=>{
        p = next();
    };
    keep.push(()=>p[0]++);
    await null;
    h();
    await null;
    return p[0];
}
function* g(p) {
    yield p[0];
    p = next();
    const h = ()=>{
        p = next();
    };
    h();
    yield p[0];
}
function* g2(p) {
    const h = ()=>{
        p = next();
    };
    yield p[0];
    h();
    yield p[0];
    p[0]++;
    yield p[0];
}
function norm(ps) {
    let s = 0;
    for (let p of ps){
        if (p[0] > p[1]) {
            p = [
                p[1],
                p[0]
            ];
        }
        p[0] += 1;
        s += p[0];
    }
    return s;
}
function byclo(ps) {
    let s = 0;
    for (let p of ps){
        const h = ()=>{
            p = next();
        };
        if (p[0] % 2 === 0) {
            h();
        }
        p[0]++;
        s += p[0];
    }
    return s;
}
const pairs = [];
for(let i = 0; i < 100; i++){
    pairs.push([
        100 - i,
        i
    ]);
}
const holders = pairs.map((p)=>({
        p: [
            p[0],
            p[1]
        ]
    }));
function rebind(xs, ys) {
    let s = 0;
    for (let p of xs){
        if (p[0] > p[1]) {
            p = [
                p[1],
                p[0]
            ];
        }
        p[0] += 1;
        s += p[0];
    }
    for (let { p } of ys){
        if (p[0] > p[1]) {
            p = [
                p[1],
                p[0]
            ];
        }
        p[0] += 1;
        s += p[0];
    }
    for (let [a, p] of xs.map((x)=>[
            1,
            x
        ])){
        p = [
            p[1] + a,
            p[0]
        ];
        p[0] += 1;
        s += p[0];
    }
    return s;
}
async function rebindAsync(xs) {
    let s = 0;
    for (let p of xs){
        await null;
        if (p[0] > p[1]) {
            p = [
                p[1],
                p[0]
            ];
        }
        p[0] += 1;
        await null;
        s += p[0];
    }
    return s;
}
async function main() {
    const start = next();
    const same = start;
    same[1] = 7;
    let s = 0;
    for(let i = 0; i < 100; i++){
        s += last(start) + last(start) + new M().m(start);
        const ps = [
            next(),
            next(),
            next()
        ];
        s += most(ps, start)[0] + most([], start)[1] + norm(ps) + byclo(ps);
        f([
            i,
            1
        ]);
        const w = [
            i,
            2
        ];
        f(w);
        w[0]++;
        f2(w);
        f2([
            i,
            3
        ]);
        await af(w);
        s += (await ag(w))[0] + await ah(w) + await ah([
            1,
            i
        ]);
        for (const v of g(w)){
            s += v;
        }
        for (const v of g2(w)){
            s += v;
        }
        for (const v of g2([
            i,
            i
        ])){
            s += v;
        }
        keep.length = 0;
    }
    console.log(rebind(pairs, holders), await rebindAsync(pairs), pairs[3], holders[3]);
    const more = [];
    for(let i = 0; i < 500; i++){
        more.push(next());
    }
    console.log(start, more.length, s, o);
}
main();
