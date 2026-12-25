const s = {
    value: 1
};
console.log(s.value);
const m = (b)=>()=>{
        if (b) {
            return Promise.resolve();
        }
    };
function k(f) {
    const r = f();
    if (r instanceof Promise) {
        return "promise";
    }
    return r === undefined ? "undefined" : "value";
}
function give(f) {
    return f();
}
const back = give(m(true));
console.log(back instanceof Promise, give(m(false)) === undefined, give(m(true)) instanceof Promise);
async function settle(f) {
    const r = await f();
    return r === undefined ? "u" : "v";
}
console.log(await settle(m(true)), await settle(m(false)), await settle(async ()=>3), await settle(()=>4));
class Bus {
    hs = [];
    on(h) {
        this.hs.push(h);
    }
    count() {
        let n = 0;
        for (const h of this.hs){
            if (h() instanceof Promise) {
                n++;
            }
        }
        return n;
    }
}
const b = new Bus();
b.on(m(true));
b.on(m(false));
b.on(async ()=>{});
b.on(()=>{});
console.log(b.count());
console.log(k(m(false)), k(m(true)), k(()=>{}), k(async ()=>{}), k(()=>1), k(()=>Promise.resolve(1)), k(()=>undefined));
function arg(r) {
    return r instanceof Promise ? "p" : typeof r;
}
console.log(arg(m(true)()), arg(m(false)()));
function wrap(f) {
    return (x)=>f(x);
}
const w = wrap((x)=>{
    if (x > 1) {
        return Promise.resolve();
    }
});
console.log(w(2) instanceof Promise, w(1));
function memo(f) {
    let done = false;
    let v;
    return ()=>{
        if (!done) {
            v = f();
            done = true;
        }
        return v;
    };
}
const once = memo(m(false));
console.log(once() === undefined, once() instanceof Promise, memo(m(true))() instanceof Promise);
