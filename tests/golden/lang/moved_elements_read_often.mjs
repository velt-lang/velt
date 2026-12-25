// Node twin of tests/golden/lang/moved_elements_read_often.velt.
class Named {
    name;
    next = null;
    constructor(n){
        this.name = n;
    }
    size() {
        return this.name.length;
    }
}
function dropFirst(q) {
    q.shift();
}
function look(q) {
    return q.length;
}
function scan(q) {
    let t = 0;
    if (q[0] !== null) {
        look(q);
        const v = q[0];
        for(let j = 0; j < v.length; j++){
            t += v.charCodeAt(j);
        }
        const parts = [
            v,
            v + "!",
            v.slice(1)
        ];
        const keep = {
            v,
            w: v
        };
        t += parts.length + keep.v.length + keep.w.length;
        q[0] = "other" + t;
        t += v.length;
        console.log(v, parts, keep);
    }
    return t;
}
function pass(q) {
    if (q[0] === null) {
        return "none";
    }
    look(q);
    const v = q[0];
    const twice = v.concat(v.toUpperCase(), String(v.length));
    return v.length > 100 ? twice : v;
}
function objs(q) {
    if (q[0] !== null) {
        const f = (a)=>{
            a.push(null);
            return a.length;
        };
        f(q);
        const v = q[0];
        q.length = 0;
        let t = v.size() + v.name.length;
        v.name = v.name + "x";
        return t + v.size();
    }
    return 0;
}
function members(q) {
    if (typeof q[0] === "string") {
        seen(q);
        const v = q[0];
        let t = 0;
        for(let j = 0; j < v.length; j++){
            t += v.charCodeAt(j);
        }
        return t + v.length;
    }
    return -1;
}
function seen(q) {
    return q.length;
}
function gone(q) {
    let t = 0;
    if (q[0] !== null) {
        dropFirst(q);
        const v = q[0];
        try {
            t += v.length;
        } catch (e) {
            console.log("caught");
        }
        t += 1;
    }
    return t;
}
async function later(q) {
    if (q[0] === null) {
        return 0;
    }
    look(q);
    const v = q[0];
    await Promise.resolve(1);
    let t = v.length;
    const w = v.concat(await Promise.resolve("later"), v);
    return t + w.length + v.length;
}
function inClosure(q) {
    if (q[0] === null) {
        return ()=>0;
    }
    look(q);
    const v = q[0];
    return ()=>{
        let t = 0;
        for(let i = 0; i < v.length; i++){
            t += v.charCodeAt(i);
        }
        return t;
    };
}
const long = "a long string that is not inline ".repeat(2);
console.log(scan([
    long,
    null
]), pass([
    long + "1",
    null
]), pass([
    long + long + long + "1",
    null
]), objs([
    new Named(long),
    null
]));
console.log(members([
    long,
    [
        1,
        2
    ]
]), members([
    [
        1
    ]
]), gone([
    long,
    long + "2",
    null
]));
const c = inClosure([
    long,
    null
]);
console.log(c(), c());
later([
    long,
    null
]).then((x)=>console.log(x));
