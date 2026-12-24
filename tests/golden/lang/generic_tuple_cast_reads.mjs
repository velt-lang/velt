class P {
    n;
    constructor(n){
        this.n = n;
    }
}
function direct(p) {
    return p[1] + 1;
}
function read(p, rounds) {
    let sum = 0;
    for(let i = 0; i < rounds; i++){
        const v = p;
        if (i % 2 === 0) {
            sum += v[1];
        } else {
            sum -= v[1] / 2;
        }
    }
    return sum;
}
function element(p) {
    const v = p;
    const first = v[0];
    return first;
}
function parts(p) {
    const [a, b] = p;
    return `${a} ${b}`;
}
function store(p) {
    const v = p;
    p[1] = 10;
    return v[1];
}
function late(p) {
    const v = p;
    const before = v[1];
    p[1] = before + 1;
    return before;
}
function loop(p) {
    const v = p;
    let sum = 0;
    for(let i = 0; i < 3; i++){
        sum += v[1];
        p[1] = 100;
    }
    return sum;
}
function bump(p) {
    p[1] += 5;
}
function call(p) {
    const v = p;
    bump(p);
    return v[1];
}
function closure(p) {
    const v = p;
    const n = v[1];
    const f = ()=>{
        v[1] = n + 1;
    };
    f();
    return n;
}
function* steps(p) {
    p[1] = 50;
    yield 1;
}
function iterate(p, it) {
    const v = p;
    let sum = 0;
    for (const x of it){
        sum += x + v[1];
    }
    return sum;
}
function* yields(p) {
    const v = p;
    yield 1;
    yield v[1];
    yield v[1];
}
async function* later(p) {
    const v = p;
    yield "first";
    yield v[1];
}
function pick(p) {
    const [a, n] = p;
    p[1] = n + 1;
    return a === null ? 0 : n;
}
function* taken(p) {
    const [, n] = p;
    yield n;
    yield n;
}
async function wait(p) {
    const v = p;
    await Promise.resolve(0);
    return v[1];
}
function object(p) {
    const v = p;
    v[1].n = 6;
    const o = v[1];
    o.n++;
}
function made(mk) {
    const v = mk();
    return v[1] * 2;
}
function inner(p) {
    const v = p;
    const i = v[0];
    i[1] = 8;
}
async function main() {
    const p = [
        1,
        2
    ];
    console.log(direct(p), read(p, 5), element(p));
    const q = [
        new P(3),
        4
    ];
    element(q).n = 5;
    console.log(JSON.stringify(q), element(q) === q[0], read(q, 3));
    console.log(parts([
        "a",
        "b"
    ]), parts([
        1,
        "c"
    ]));
    console.log(store(p), late(p), loop(p), call(p));
    console.log(closure(p), p[1], iterate(p, steps(p)));
    const w = wait(p);
    p[1] = 60;
    console.log(await w);
    console.log(p[1], made(()=>p));
    const o = [
        "s",
        {
            n: 1
        }
    ];
    object(o);
    console.log(JSON.stringify(o));
    const n = [
        [
            "s",
            1
        ],
        2
    ];
    inner(n);
    console.log(JSON.stringify(n));
    const y = [
        1,
        2
    ];
    const got = [];
    for (const x of yields(y)){
        got.push(x);
        y[1] += 7;
    }
    for (const x of taken(y)){
        got.push(x);
        y[1] = 0;
    }
    const t = [
        1,
        "old"
    ];
    for await (const s of later(t)){
        t[1] = "new";
        console.log(s);
    }
    console.log(got.join(), pick([
        4,
        5
    ]), pick([
        "a",
        6
    ]));
}
main();
