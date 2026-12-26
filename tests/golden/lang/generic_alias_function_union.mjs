// Node twin of generic_alias_function_union.velt: prints its .out.

function part(p) {
    return (typeof p === "function" ? p() : p).a;
}
console.log(part({
    a: 1
}), part(()=>({
        a: 2
    })));
function maybe(p, s) {
    if (p === null) {
        return s;
    }
    const x = typeof p === "function" ? p(s) : p;
    return {
        ...s,
        ...x
    };
}
console.log(maybe(null, {
    n: 1
}), maybe({
    n: 2
}, {
    n: 1
}), maybe((s)=>({
        n: s.n + 5
    }), {
    n: 1
}));
function store(init) {
    let s = init;
    return [
        ()=>s,
        (p)=>{
            s = {
                ...s,
                ...typeof p === "function" ? p(s) : p
            };
        }
    ];
}
const [get, set] = store({
    n: 1,
    w: "a"
});
set({
    n: 4
});
set((s)=>({
        w: s.w + s.n
    }));
console.log(get());
const api = {
    setState: set,
    getState: get
};
api.setState((s)=>({
        n: s.n + 1
    }));
console.log(api.getState());
const both = [
    {
        n: 1
    },
    (s)=>({
            n: s.n
        })
];
console.log(both.length, typeof both[1]);
