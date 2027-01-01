function parsed(text) {
    return JSON.parse(text);
}
const o = parsed('{"x":1,"extra":"a"}');
const p = o;
o.x = 5;
console.log(p.x);
p.x = 6;
p.y = 7;
console.log(o.x, o.y, Object.keys(p).join());
const frozen = parsed('{"x":2}');
Object.freeze(frozen);
console.log(Object.isFrozen(frozen), Object.isFrozen(p));
o.x = 8;
delete o.extra;
o.late = true;
console.log(p.x, JSON.stringify(p), "late" in p);
Object.freeze(p);
for (const write of [
    ()=>{
        o.x = 9;
    },
    ()=>{
        p.x = 9;
    },
    ()=>{
        o.more = 1;
    },
    ()=>{
        delete o.y;
    }
]){
    try {
        write();
        console.log("went");
    } catch (e) {
        console.log(e.message);
    }
}
console.log(JSON.stringify(o), p.x);
