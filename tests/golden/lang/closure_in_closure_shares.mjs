const keep = [];
const seen = ()=>keep.splice(0).map((f)=>f()).join(" ");
function number() {
    let v = 0;
    const f = ()=>{
        v++;
        keep.push(()=>`${v}`);
    };
    f();
    f();
    f();
    return seen();
}
function returned() {
    let v = 0;
    return {
        add: ()=>{
            v++;
            return ()=>v;
        }
    };
}
function called() {
    let sum = 0;
    let text = "";
    [
        1,
        2,
        3
    ].forEach((n)=>{
        sum += n;
        text += `${n}`;
        keep.push(()=>`${sum}${text}`);
    });
    return seen();
}
function values(first) {
    let list = [
        1
    ];
    let object = {
        n: 1
    };
    let pair = [
        1,
        "p"
    ];
    let none = null;
    const f = ()=>{
        first += "!";
        list = [
            ...list,
            list.length
        ];
        object = {
            n: object.n + 1
        };
        pair = [
            pair[0] + 1,
            `${pair[1]}q`
        ];
        none = none === null ? "one" : `${none}+`;
        keep.push(()=>`${first} ${list.join("")} ${object.n} ${pair.join("")} ${none}`);
    };
    f();
    f();
    return seen();
}
function deep() {
    let v = 1;
    const a = ()=>{
        const b = ()=>{
            const c = ()=>{
                v *= 2;
                keep.push(()=>`c${v}`);
            };
            c();
            keep.push(()=>`b${v}`);
        };
        b();
        b();
    };
    a();
    a();
    return seen();
}
function declared() {
    let v = 0;
    function f() {
        for(let i = 0; i < 2; i++){
            v += 1;
        }
        keep.push(()=>`${v}`);
    }
    f();
    f();
    return seen();
}
function own(n) {
    let v = n;
    const f = ()=>{
        v++;
        return ()=>`${v}`;
    };
    f();
    return f();
}
function* turns() {
    let v = 0;
    const f = ()=>{
        v++;
        keep.push(()=>`${v}`);
    };
    f();
    yield 1;
    f();
}
async function later() {
    let v = 0;
    const f = ()=>{
        v++;
        setTimeout(()=>{
            keep.push(()=>`t${v}`);
        }, 1);
    };
    f();
    f();
    f();
    await new Promise((done)=>setTimeout(done, 30));
    console.log(seen());
}
console.log(number());
const o = returned();
const x = o.add();
const y = o.add();
console.log(x(), y());
console.log(called());
console.log(values("f"));
console.log(deep());
console.log(declared());
const [p, q] = [
    own(1),
    own(10)
];
console.log(p(), q(), p());
for (const _ of turns()){
    keep.push(()=>"y");
}
console.log(seen());
await later();
