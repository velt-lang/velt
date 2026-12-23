// Node twin of key_order_converted.velt.
const a = {
    x: 1,
    k: "a"
};
function f(u) {
    return u.k === "a" ? {
        ...u,
        x: 9
    } : u;
}
function g() {
    const l = {
        x: 1,
        k: "a"
    };
    return {
        ...l,
        x: 3
    };
}
console.log(JSON.stringify(f(a)), JSON.stringify(g()));
function f2(u) {
    if (u.k === "a") {
        const r = {
            ...u,
            x: 9
        };
        return JSON.stringify(r) + Object.keys(u).join();
    }
    return "";
}
console.log("local", f2(a));
function f3(u) {
    if (u.k !== "a") {
        return u;
    }
    return {
        ...u,
        x: 9
    };
}
console.log("return", JSON.stringify(f3(a)));
const u = a;
console.log("asis", JSON.stringify(u), Object.keys(u).join(), u);
const us = [
    a,
    {
        k: "b"
    },
    {
        x: 4,
        k: "a"
    },
    {
        k: "a",
        x: 5
    }
];
console.log("arr", JSON.stringify(us), JSON.stringify(us.map(f)));
function sw(u) {
    switch(u.k){
        case "a":
            return {
                ...u,
                x: 2
            };
        case "b":
            return {
                ...u
            };
    }
}
console.log("switch", JSON.stringify(us.map(sw)));
function h(c) {
    return typeof c === "string" ? c : JSON.stringify({
        ...c,
        p: "n"
    });
}
const q1 = {
    q: 1
};
const q2 = {
    q: 1,
    p: "z"
};
console.log("typeof", h(q1), h(q2), h("s"));
function n(o) {
    return o ? JSON.stringify({
        ...o,
        x: 7
    }) : "null";
}
console.log("null", n(a), n(null));
class H {
    u;
    constructor(u){
        this.u = u;
    }
    go() {
        return this.u.k === "a" ? {
            ...this.u,
            x: 3
        } : this.u;
    }
}
console.log("field", JSON.stringify(new H(a).go()));
async function as(u) {
    await Promise.resolve();
    return u.k === "a" ? {
        ...u,
        x: 9
    } : u;
}
console.log("async", JSON.stringify(await as(a)));
const cl = (u)=>u.k === "a" ? {
        ...u,
        x: 11
    } : u;
console.log("arrow", JSON.stringify(cl(a)));
function red(s, ev) {
    return ev.type === "set" && s.k === "a" ? {
        ...s,
        x: ev.v
    } : s;
}
console.log("reduce", JSON.stringify(red(a, {
    type: "set",
    v: 5
})));
