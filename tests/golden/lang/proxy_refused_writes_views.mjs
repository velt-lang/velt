let ans = false;
let boom = false;
function mk() {
    return new Proxy({ a: 1, b: 2 }, {
        get(t, k) {
            if (boom) {
                throw new Error("get " + String(k));
            }
            return t[k];
        },
        set(t, k, v) {
            if (ans) {
                t[k] = v;
            }
            return ans;
        },
        deleteProperty(t, k) {
            if (ans) {
                delete t[k];
            }
            return ans;
        },
    });
}
const r = mk();
function put(x) {
    x.b = 1;
}
function add(x) {
    x.b += 3;
}
function inc(x) {
    x.b++;
}
function del(x) {
    delete x.b;
}
function key(x, k) {
    x[k] = 2;
}
function deep(x) {
    put(x);
}
for (const f of [put, add, inc, del, deep, (x) => key(x, "q")]) {
    try {
        f(r);
        console.log("no");
    }
    catch (e) {
        console.log(e.name, e.message);
    }
}
function asg(x) {
    Object.assign(x, { b: 9 });
}
try {
    asg(r);
    console.log("no");
}
catch (e) {
    console.log(e.name, e.message);
}
const p = new Proxy({ a: "x", b: "y" }, {
    set() {
        return false;
    },
    deleteProperty() {
        return false;
    },
});
function wr(x) {
    x.a = "z";
}
try {
    wr(p);
    console.log("no");
}
catch (e) {
    console.log(e.name, e.message);
}
const q = p;
function aw(x) {
    x.b = "z";
}
function ad(x) {
    delete x.b;
}
try {
    aw(q);
    console.log("no");
}
catch (e) {
    console.log(e.name, e.message);
}
try {
    ad(q);
    console.log("no");
}
catch (e) {
    console.log(e.name, e.message);
}
