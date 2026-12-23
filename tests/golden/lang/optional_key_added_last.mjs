const made = ()=>({
        a: 1,
        c: 2
    });
const keys = (label, o)=>{
    console.log(label, Object.keys(o).join(), JSON.stringify(o));
};
function throughAny() {
    const s = made();
    const u = s;
    u.b = "x";
    keys("any", s);
    delete u.b;
    u["b"] = "y";
    keys("any, again", s);
    console.log(s);
    for(const k in s){
        console.log(k);
    }
    keys("copy", {
        ...s
    });
}
function throughProxy() {
    const s = made();
    const p = new Proxy(s, {
        set (target, key, value, receiver) {
            return Reflect.set(target, key, value, receiver);
        }
    });
    p.b = "x";
    keys("proxy", s);
    keys("proxy itself", p);
    delete p.b;
    p.b = "y";
    keys("proxy, again", s);
}
function reactive(target) {
    return new Proxy(target, {
        get (t, k) {
            const v = t[k];
            return typeof v === "object" && v !== null ? reactive(v) : v;
        },
        set (t, k, v) {
            t[k] = v;
            return true;
        }
    });
}
function throughReactive() {
    const s = {
        a: 1,
        c: 2,
        in: {
            y: 1
        }
    };
    const r = reactive(s);
    r.b = "z";
    r.in.x = 5;
    keys("reactive", s);
}
function throughView() {
    const s = {
        a: 1,
        b: "x",
        c: 2
    };
    const v = s;
    delete v.b;
    v.b = "n";
    keys("view", s);
    const r = made();
    const record = r;
    record["b"] = "q";
    keys("record", r);
}
function mark(x) {
    x.b = "m";
}
function throughInterface() {
    const o = {
        a: 1,
        c: 2,
        name () {
            return "n";
        }
    };
    const named = o;
    named.b = "x";
    console.log("interface", Object.keys(o).join());
    const s = {
        a: 1,
        c: 2,
        d: 3
    };
    mark(s);
    keys("generic", s);
}
throughAny();
throughProxy();
throughReactive();
throughView();
throughInterface();
const there = {
    a: 1,
    b: "x",
    c: 2
};
const held = there;
held.b = "y";
keys("there", there);
