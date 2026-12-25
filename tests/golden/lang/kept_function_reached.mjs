// The program of kept_function_reached.velt, without its types.
const kept = [];
function reg(h) {
    kept.push(h);
    return ()=>kept[kept.length - 1] === h;
}
const on = reg;
console.log(on((s)=>{})(), reg((s)=>{})());
function fwd(r) {
    return r((s)=>{})();
}
console.log(fwd(reg), fwd(on), fwd((h)=>reg(h)));
class Src {
    go() {
        return this.sub((s)=>{});
    }
}
class S1 extends Src {
    hs = [];
    sub(h) {
        this.hs.push(h);
        return this.hs.includes(h);
    }
}
class S2 extends S1 {
    sub(h) {
        return super.sub(h);
    }
}
console.log(new S1().go(), new S2().go());
const srcs = [
    new S1(),
    new S2()
];
for (const x of srcs){
    console.log(x.sub((s)=>{}));
}
function gen(put, t) {
    return put(t).includes(t);
}
const store = [];
console.log(gen((t)=>{
    store.push(t);
    return store;
}, (s)=>{}));
const o = {
    list: new Map(),
    set (k, h) {
        this.list.set(k, h);
        return this.list.get(k) === h;
    }
};
console.log(o.set("a", (s)=>{}));
let last = null;
const setLast = (h)=>{
    last = h;
    return ()=>last === h;
};
console.log(setLast((s)=>{})());
const pair = (h)=>{
    const p = {
        a: h,
        b: h
    };
    return p.a === p.b && p.a === h;
};
console.log(pair((s)=>{}));
const ret = (h)=>h;
const g = ret((s)=>{});
console.log(g === g, ret(g) === g);
