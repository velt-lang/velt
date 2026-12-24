// Node twin of captured_let_throws.velt: prints its .out.

function num(x) {
    if (x < 0) {
        throw new Error("neg " + x);
    }
    return x;
}
function text(x) {
    if (x < 0) {
        throw new Error("no text " + x);
    }
    return "text ".repeat(4) + x;
}
async function late(x) {
    await null;
    return text(x);
}
const kept = [];
function plain(x) {
    let n = num(x);
    kept.push(()=>n);
    n++;
    console.log("plain", n);
}
async function waits(x) {
    try {
        let n = num(x);
        let s = await late(x - 1) + text(x - 2);
        const g = ()=>s + n;
        await null;
        n++;
        s += "!";
        console.log(g());
    } catch (e) {
        console.log(e.message);
    }
}
function* gives(x) {
    for(let i = 0; i < 3; i++){
        let n = num(x - i);
        const g = ()=>n;
        yield g();
        n += 10;
        yield g();
    }
}
function opened(o, x) {
    let { n = num(x) } = o;
    kept.push(()=>n);
    n++;
    console.log("opened", n);
}
for (const x of [
    1,
    -1
]){
    try {
        plain(x);
    } catch (e) {
        console.log(e.message);
    }
    try {
        opened({}, x);
    } catch (e) {
        console.log(e.message);
    }
}
for (const x of [
    2,
    1,
    0,
    -1
]){
    await waits(x);
}
for (const x of [
    2,
    1,
    -1
]){
    try {
        for (const v of gives(x)){
            console.log(v);
        }
    } catch (e) {
        console.log(e.message);
    }
}
function either(x) {
    return x > 5 ? num(x) : text(x);
}
function named(x) {
    return x > 5 ? {
        kind: "b",
        size: num(x)
    } : {
        kind: "a",
        name: text(x)
    };
}
async function unions(x) {
    try {
        let n = either(x);
        let d = x > 5 ? new Date(num(x)) : text(x - 1);
        let o = named(x - 2);
        const g = ()=>[
                n,
                typeof d,
                o.kind
            ];
        await null;
        n = n === 7 ? "seven" : 2;
        o = {
            kind: "b",
            size: 1
        };
        d = "day";
        console.log(g());
    } catch (e) {
        console.log(e.message);
    }
}
for (const x of [
    7,
    2,
    1,
    0,
    -1
]){
    await unions(x);
}
console.log(kept.map((f)=>f()));
kept.length = 0;
