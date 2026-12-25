class Bad extends Error {
    code = 7;
}
const lit = {
    a: 1,
    get b () {
        throw new Bad("literal");
    }
};
const base = {
    v: 1,
    get w () {
        return lit.b;
    }
};
class N {
    toJSON() {
        return {
            z: this.z
        };
    }
    get z() {
        throw new Bad("in toJSON");
    }
}
const plain = {
    get a () {
        return 1;
    },
    id () {
        return "plain";
    }
};
Object.defineProperty(plain, "a", {
    enumerable: true,
    get () {
        throw new Bad("defined");
    }
});
function save(v) {
    return JSON.stringify(v);
}
function typed(v) {
    return JSON.stringify(v);
}
function nested(v) {
    return JSON.stringify({
        x: [
            v
        ]
    }, null, 2);
}
function gen(v) {
    return JSON.stringify(v);
}
class W {
    body() {
        return JSON.stringify(lit);
    }
}
function check(name, f) {
    try {
        console.log(name, f());
    } catch (e) {
        console.log(name, e instanceof Bad ? "Bad " + e.message : "other " + String(e));
    }
}
check("literal", ()=>save(lit));
check("typed", ()=>typed(lit));
check("nested", ()=>nested(lit));
check("generic", ()=>gen(lit));
check("method", ()=>new W().body());
check("reads", ()=>save(base));
check("toJSON", ()=>save(new N()));
check("defined", ()=>save(plain));
check("fine", ()=>save({
        get ok () {
            return 1;
        }
    }));
check("fine2", ()=>save({
        q: "z"
    }));
console.log([
    {
        k: 2
    },
    {
        k: 1
    }
].sort((a, b)=>JSON.stringify(a) < JSON.stringify(b) ? -1 : 1).map((x)=>x.k).join());
(async ()=>{
    try {
        await (async ()=>save(lit))();
    } catch (e) {
        console.log("async", String(e));
    }
})();
