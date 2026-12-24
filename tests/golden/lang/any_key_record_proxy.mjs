const log = [];
const p = new Proxy({
    a: 1,
    "3": 2
}, {
    get (t, k) {
        log.push("get " + String(k));
        return Reflect.get(t, k);
    },
    set (t, k, v) {
        log.push("set " + String(k));
        return Reflect.set(t, k, v);
    },
    has (t, k) {
        log.push("has " + String(k));
        return Reflect.has(t, k);
    },
    deleteProperty (t, k) {
        log.push("del " + String(k));
        return Reflect.deleteProperty(t, k);
    }
});
const n = 3;
const b = true;
const s = Symbol("q");
console.log(p[n]);
p[n] = 5;
p[b] = 6;
p[n] += 1;
console.log(p[n], n in p);
delete p[b];
p[s] = 1;
console.log(p[s]);
console.log(log.join("\n"));
const acc = {};
let hidden = 1;
Object.defineProperty(acc, "7", {
    get: ()=>hidden,
    set: (v)=>{
        hidden = v * 2;
    },
    configurable: true
});
const seven = 7;
console.log(acc[seven]);
acc[seven] = 10;
console.log(acc[seven], hidden, Object.hasOwn(acc, seven));
acc[seven] += 1;
console.log(hidden);
delete acc[seven];
console.log(Object.hasOwn(acc, seven));
