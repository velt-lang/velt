let state = {
    d: 1,
    q: "a"
};
const box = {
    s: state
};
const list = [
    state,
    state
];
let n = 1;
let at = 0;
const next = ()=>{
    n++;
    state = {
        d: n,
        q: "q" + n
    };
    box.s = state;
    list[0] = state;
    list[1] = {
        d: -n,
        q: ""
    };
    at = 1 - at;
    return n;
};
console.log({
    id: next(),
    ...state
});
console.log({
    ...state,
    id: next()
}, {
    ...state,
    id: next(),
    ...state
});
console.log({
    d: next(),
    ...state
}, {
    q: "z" + next(),
    ...state,
    d: next()
});
console.log({
    id: next(),
    ...box.s
}, {
    id: next(),
    ...list[at]
});
console.log({
    v: [
        next()
    ],
    ...state
}, {
    v: {
        ...state,
        z: next()
    },
    ...state
});
console.log({
    id: (state = {
        d: 100,
        q: "as"
    }, 1),
    ...state
}, {
    id: state.d,
    ...state
});
console.log({
    a: next(),
    b: next(),
    ...state,
    c: next(),
    ...box.s
});
class Holder {
    static make() {
        return {
            id: next(),
            ...state
        };
    }
    get value() {
        return next();
    }
}
const { id, ...rest } = Holder.make();
console.log(id, rest, {
    v: new Holder().value,
    ...state
}, [
    {
        id: next(),
        ...state
    }
]);
let maybe = state;
const flip = ()=>{
    maybe = maybe ? undefined : state;
    return n;
};
console.log({
    id: flip(),
    ...maybe
}, {
    id: flip(),
    ...maybe
});
const kept = (k)=>({
        x: "x" + k,
        d: k
    });
const keeps = [
    kept(1)
];
let one = kept(2);
const swap = (k)=>{
    keeps[0] = kept(k);
    one = kept(k + 1);
    return k;
};
console.log({
    w: swap(3),
    ...keeps[0]
}, {
    w: swap(5),
    ...one
}, {
    d: swap(7),
    ...one
});
function* steps() {
    yield {
        id: next(),
        ...state
    };
}
async function main() {
    const later = async ()=>{
        await null;
        return next();
    };
    console.log({
        id: await later(),
        ...state
    }, {
        ...state,
        id: await later(),
        ...state
    });
    let local = {
        d: 0,
        q: "l"
    };
    const bump = ()=>{
        local = {
            d: local.d + 1,
            q: "n"
        };
        return local.d;
    };
    for (const k of [
        1,
        2
    ]){
        console.log({
            k: k + bump(),
            ...local
        });
    }
    for (const s of steps()){
        console.log(s);
    }
}
main();
