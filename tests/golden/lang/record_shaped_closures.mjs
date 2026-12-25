// Twin of record_shaped_closures.velt (Node 22).

function one() {
    let n = 0;
    return {
        a: ()=>{
            n += 1;
            return n;
        }
    };
}
function two() {
    let n = 10;
    return {
        inc: ()=>++n,
        get: ()=>n
    };
}
function three(step) {
    let n = 0;
    return {
        inc: ()=>n += step,
        dec: ()=>n -= step,
        get: ()=>n
    };
}
const o = one();
const other = one();
console.log("one", o.a(), o.a(), other.a(), one().a());
const t = two();
console.log("two", t.inc(), t.inc(), t.get());
const h = three(5);
console.log("three", h.inc(), h.inc(), h.dec(), h.get());
function texts(name) {
    const label = name + "!";
    const list = [
        name
    ];
    return {
        text: ()=>label,
        add: ()=>{
            list.push(label);
            return list.join(" ");
        }
    };
}
const words = texts("hey");
console.log("texts", words.text(), "|", words.add(), "|", words.add());
function nested() {
    let n = 0;
    return {
        up: {
            a: ()=>++n
        },
        down: {
            a: ()=>--n,
            b: ()=>n * 100
        }
    };
}
const deep = nested();
console.log("nested", deep.up.a(), deep.up.a(), deep.down.a(), deep.down.b());
function lists() {
    let n = 0;
    return {
        all: [
            ()=>++n,
            ()=>n += 10
        ]
    };
}
const all = lists().all;
console.log("lists", all[0](), all[1](), all[0]());
function chosen(up) {
    let n = 0;
    return {
        go: up ? ()=>++n : ()=>--n
    };
}
const up = chosen(true);
const down = chosen(false);
console.log("chosen", up.go(), up.go(), down.go(), down.go());
function converted() {
    let sum = 0;
    return {
        add: (n)=>sum += n,
        text: (n)=>`${sum}-${n}`
    };
}
const conv = converted();
console.log("converted", conv.add(3, ""), conv.add(4, ""), conv.text(1, ""));
function maybe() {
    let n = 0;
    return {
        a: ()=>++n,
        b: undefined
    };
}
const some = maybe();
console.log("maybe", some.a?.(), some.a?.(), some.b?.());
function mixed() {
    let n = 0;
    return {
        a: ()=>++n,
        k: "k"
    };
}
const anys = mixed();
console.log("any", anys.a(), anys.a(), anys.k);
const pushed = [];
let stored = {};
const byName = new Map();
function fill() {
    for(let i = 0; i < 3; i++){
        let n = i * 10;
        pushed.push({
            a: ()=>++n
        });
    }
    let n = 7;
    stored = {
        a: ()=>++n
    };
    byName.set("m", {
        a: ()=>n += 100,
        b: ()=>n
    });
}
fill();
console.log("pushed", pushed.map((r)=>r.a()).join(), pushed.map((r)=>r.a()).join());
console.log("stored", stored.a(), byName.get("m").a(), stored.a(), byName.get("m").b());
class Counter {
    n = 0;
    api;
    constructor(start){
        let calls = start;
        this.api = {
            call: ()=>++calls
        };
    }
    methods() {
        return {
            inc: ()=>++this.n,
            get: ()=>this.n
        };
    }
}
function counter() {
    return new Counter(40);
}
const c = counter();
const m = c.methods();
console.log("class", c.api.call(), c.api.call(), m.inc(), m.inc(), m.get(), c.n);
function hold(f) {
    return {
        f
    };
}
function held() {
    let n = 0;
    return hold(()=>n += 2);
}
const kept = held();
console.log("held", kept.f(), kept.f());
function both(f, g) {
    return {
        f,
        g,
        again: f
    };
}
function bothHeld() {
    let n = 0;
    return both(()=>++n, ()=>n += 10);
}
const pair = bothHeld();
console.log("both", pair.f(), pair.g(), pair.again());
function wrap(value) {
    let last = value;
    return {
        get: ()=>last,
        same: ()=>last = value
    };
}
const w = wrap("wrapped" + 1);
const ws = wrap([
    1,
    2
]);
console.log("generic", w.get(), w.same(), ws.get().length, ws.same().join());
async function later() {
    let n = 0;
    const before = {
        a: ()=>++n
    };
    await null;
    before.a();
    return {
        a: ()=>n += 10,
        b: ()=>n
    };
}
const l = await later();
console.log("async", l.a(), l.a(), l.b());
console.log("async", (await later()).a());
async function across() {
    let total = 0;
    const others = [
        ()=>{
            total++;
        }
    ];
    const recs = {
        add: (n)=>{
            total += n;
            return total;
        }
    };
    for(let i = 0; i < 3; i++){
        const words = [
            1,
            2,
            3
        ].map((x)=>`${x + i}`);
        await Promise.resolve();
        console.log("across", words.join("-"));
    }
    console.log("across", recs["add"](6));
    others[0]();
    console.log("across", total);
}
await across();
function local() {
    let n = 0;
    const r = {
        a: ()=>++n
    };
    r.a();
    n += 10;
    r.a();
    return n;
}
console.log("local", local());
