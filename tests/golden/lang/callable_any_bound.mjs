const f = Object.assign((p)=>"s" + p, {
    name2: "f"
});
function use(t) {
    return t;
}
console.log(use(f)(3), use(f).name2, use(f) === f);
const g = Object.assign((q, k)=>"g" + q + (k ?? "-"), {
    p: 1,
    extra: [
        2
    ]
});
function marked(t) {
    console.log(t(5), t.p, t === g);
    return t;
}
console.log(marked(g)(3, "k"), marked(g).extra);
function plain(t) {
    const held = t;
    console.log(t(1, "x"), held(2));
    return t;
}
console.log(plain(g)(3), plain(g).p, plain((n)=>n + 1)(4));
function known(t, u) {
    const held = t;
    return held === u && t === u;
}
const inc = (n)=>n + 1;
console.log(known(inc, inc), known(inc, g));
function exact(t) {
    return t(t.p);
}
console.log(exact(g));
const checked = Object.assign((s)=>{
    if (s === "bad") {
        throw new Error("no " + s);
    }
    return s.length;
}, {
    name2: "checked"
});
function attempt(t, s) {
    try {
        return t.name2 + t(s);
    } catch (e) {
        return e.message;
    }
}
console.log(attempt(checked, "good"), attempt(checked, "bad"));
const seen = [
    "cap" + 1
];
const keeps = Object.assign((k)=>seen.push(k), {
    name2: "keeps"
});
function each(t, ...xs) {
    xs.forEach((x)=>t(x));
    return t(...xs);
}
console.log(each(keeps, "a", "b"), seen.join());
function component(setup, name) {
    return Object.assign((props)=>setup({
            props
        })(), {
        __setup: setup,
        __props: null,
        __name: name
    });
}
const Inner = component((ctx)=>()=>"in " + ctx.props.n, "Inner");
function lazy(loader) {
    let got = null;
    return {
        load: async ()=>{
            got = await loader();
            return got.__name + got.__setup({
                props: {
                    n: 9
                }
            })();
        },
        get: ()=>got
    };
}
const late = lazy(async ()=>Inner);
late.load().then((s)=>{
    const c = late.get();
    console.log(s, c === Inner, c?.({
        n: 4
    }));
});
