// Node twin of narrow_function_or_partial.velt: prints its .out.

function set(p, s) {
    const x = typeof p === "function" ? p(s) : p;
    return {
        ...s,
        ...x
    };
}
console.log(set({
    n: 2
}, {
    n: 1,
    w: "a"
}), set((s)=>({
        n: s.n + 1
    }), {
    n: 1,
    w: "a"
}));
class Store {
    #s;
    #subs = [];
    constructor(s){
        this.#s = s;
    }
    get() {
        return this.#s;
    }
    on(f) {
        this.#subs.push(f);
    }
    setState(p) {
        const next = p instanceof Function ? p(this.#s) : p;
        this.#s = Object.assign({}, this.#s, next);
        for (const f of this.#subs){
            f(this.#s);
        }
    }
    patch(p) {
        if (typeof p !== "function") {
            this.#s = {
                ...this.#s,
                ...p
            };
            return;
        }
        this.#s = {
            ...this.#s,
            ...p(this.#s)
        };
    }
}
const st = new Store({
    n: 1,
    name: "a"
});
st.on((s)=>console.log("now", s));
st.setState({
    n: 5
});
st.setState((s)=>({
        n: s.n * 2,
        name: s.name + "b"
    }));
st.patch({
    name: "z"
});
st.patch((s)=>({
        n: s.n + 1
    }));
console.log(st.get());
function pick(p, s) {
    if (typeof p === "function") {
        return p(s).a;
    }
    return p.a;
}
console.log(pick({
    a: 1
}, {
    a: 0,
    b: ""
}), pick((s)=>({
        a: s.b.length
    }), {
    a: 0,
    b: "four"
}));
async function later(p, s) {
    const x = typeof p === "function" ? await p(s) : p;
    return {
        ...s,
        ...x
    };
}
console.log(await later(async (s)=>({
        q: s.q + 1
    }), {
    q: 1
}), await later({
    q: 9
}, {
    q: 1
}));
function each(ps, s) {
    let out = s;
    for (const p of ps){
        if (typeof p === "function") {
            out = {
                ...out,
                ...p(out)
            };
            continue;
        }
        out = {
            ...out,
            ...p
        };
    }
    return out;
}
console.log(each([
    {
        n: 2
    },
    (s)=>({
            n: s.n * 5
        }),
    {
        w: "z"
    }
], {
    n: 1,
    w: "a"
}));
function sw(p, s) {
    switch(typeof p){
        case "function":
            return p(s);
        default:
            return p;
    }
}
console.log(sw((s)=>({
        w: s.w + "!"
    }), {
    n: 1,
    w: "a"
}), sw({
    n: 3
}, {
    n: 1,
    w: "a"
}));
