function start() {
    let value;
    let other;
    let third = undefined;
    Promise.resolve(3).then((v)=>{
        value = v;
        other = {
            v
        };
        third = [
            v
        ];
    });
    return {
        get value () {
            return value;
        },
        get other () {
            return other;
        },
        third: ()=>third,
        kind: ()=>typeof value,
        has: ()=>value !== undefined && other != null,
        or: ()=>value ?? "none"
    };
}
const s = start();
function show() {
    console.log(s.value, s.other, s.third(), s.kind(), s.has(), s.or());
}
show();
let top;
function readTop() {
    return top;
}
console.log(readTop());
setTimeout(()=>{
    top = "set";
}, 0);
class Cell {
    get;
    set;
    constructor(){
        let held;
        this.get = ()=>held;
        this.set = (v)=>{
            held = v;
        };
    }
}
const c = new Cell();
console.log(c.get());
c.set("a");
console.log(c.get());
function counter() {
    let n;
    const inc = ()=>{
        n = (n ?? 0) + 1;
        return n;
    };
    const peek = ()=>n;
    return {
        inc,
        peek
    };
}
const k = counter();
console.log(k.peek(), k.inc(), k.inc(), k.peek());
function compound() {
    let t;
    const add = (x)=>{
        t += x;
    };
    add("b");
    return ()=>t;
}
console.log(compound()());
async function main() {
    await null;
    await null;
    show();
    await new Promise((r)=>setTimeout(r, 1));
    console.log(readTop());
}
main();
