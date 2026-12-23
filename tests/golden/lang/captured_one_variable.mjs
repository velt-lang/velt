// check: no leaks
// A function and every closure in it see one variable: whichever of them assigns it, in a loop's
// step, in an async function or a generator, and when several closures hold it (#5723, #5724).

const keep = [];
const all = ()=>keep.splice(0).map((k)=>String(k())).join(" ");
function run(f) {
    f();
}
function step() {
    let i = 0;
    let q = "a";
    const seen = [];
    const r = ()=>{
        q = "b";
        seen.push(i);
        return "x";
    };
    for(; i < 3; i++){
        q += r();
    }
    let k = 0;
    keep.push(()=>k);
    for(; k < 4; k += 2){
        keep.push(()=>k * 10);
    }
    for(let own = 0; own < 2; own++){
        keep.push(()=>own);
    }
    return `${seen.join()} ${q} ${k}`;
}
console.log(step(), all());
async function both(q) {
    const h = ()=>{
        q++;
    };
    q = 7;
    h();
    return q;
}
async function swap(p, q) {
    keep.push(()=>p);
    [p, q] = [
        q,
        p
    ];
    await null;
    p += "!";
    return p + q;
}
async function objects(p) {
    keep.push(()=>p.n);
    run(()=>{
        p = {
            n: 5
        };
    });
    await null;
    p.n++;
    return p.n;
}
function* counted(p, q) {
    const h = ()=>{
        p = q;
    };
    yield p;
    h();
    q = 9;
    yield p + q;
    keep.push(()=>q + p);
    q++;
}
async function* counting(p) {
    const h = ()=>{
        p *= 2;
    };
    h();
    yield p;
    await null;
    h();
    yield p;
    keep.push(()=>p);
    p++;
}
class Box {
    async m(p) {
        keep.push(()=>p.join());
        p = [
            1
        ];
        await null;
        run(()=>{
            p = [
                ...p,
                2
            ];
        });
        return p.join();
    }
}
async function held(p, q) {
    keep.push(()=>q);
    {
        const h = ()=>{
            p = q;
        };
        h();
    }
    run(()=>{
        q = 7;
    });
    return q + p;
}
function tuples(p, q) {
    keep.push(()=>q[0]);
    const h = ()=>{
        const h2 = ()=>{
            p = q;
        };
        h2();
    };
    h();
    run(()=>{
        q = [
            7,
            7
        ];
    });
    return p.join();
}
function elements(p) {
    keep.push(()=>{
        p[0]++;
        return p.join();
    });
    keep.push(()=>p[0]);
    p[1] = 8;
    const c = [
        1,
        2
    ];
    [
        3,
        4
    ].forEach((x)=>{
        c[0] += x;
    });
    const same = c;
    run(()=>{
        run(()=>{
            same[1]++;
        });
    });
    return `${p.join()} ${c.join()}`;
}
async function main() {
    console.log(await both(2));
    console.log(await swap("a", "b"), all());
    console.log(await objects({
        n: 1
    }), all());
    console.log([
        ...counted(1, 2)
    ].join(), all());
    const got = [];
    for await (const v of counting(3)){
        got.push(v);
    }
    console.log(got.join(), all());
    console.log(await new Box().m([
        0
    ]), all());
    console.log(await held(1, 2), all());
    console.log(tuples([
        1,
        1
    ], [
        2,
        2
    ]), all());
    console.log(elements([
        4,
        5
    ]), all());
}
await main();
