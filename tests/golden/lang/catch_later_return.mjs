// Node twin of catch_later_return.velt: prints its .out.

const frozen = {
    n: 2,
    a: 1
};
Object.freeze(frozen);
const free = {
    n: 1,
    a: 1
};
function write(o) {
    try {
        o.n = 9;
    } catch (e) {
        return e.message;
    }
    return "wrote " + o.n;
}
console.log(write(free), write(frozen));
function remove(o) {
    try {
        delete o.a;
    } catch (e) {
        const m = e.message;
        return m;
    }
    return "gone";
}
console.log(remove(free), remove(frozen));
const size = (o)=>{
    try {
        o.n++;
    } catch (e) {
        return e.message.length;
    }
    return o.n;
};
console.log(size(free), size(frozen));
function member(x) {
    try {
        return "v " + x.y.z;
    } catch (e) {
        return e.name;
    }
}
console.log(member({
    y: {
        z: 1
    }
}), member({
    y: null
}));
function read(x) {
    let r = "";
    try {
        r = "v " + x.y.z;
    } catch (e) {
        return e.message;
    }
    return r;
}
console.log(read({
    y: {
        z: 1
    }
}), read({
    y: null
}));
async function later(o) {
    await null;
    try {
        o.n = 7;
    } catch (e) {
        return e.message;
    }
    return "" + o.n;
}
console.log(await later(free), await later(frozen));
class Box {
    o;
    constructor(o){
        this.o = o;
    }
    set(v) {
        try {
            this.o.n = v;
        } catch (e) {
            return {
                ok: false,
                why: e.message
            };
        }
        return {
            ok: true,
            why: ""
        };
    }
    get twice() {
        try {
            this.o.n *= 2;
        } catch (e) {
            return String(e.message);
        }
        return `${this.o.n}`;
    }
}
console.log(new Box(free).set(3), new Box(frozen).set(3), new Box(free).twice, new Box(frozen).twice);
const words = [
    "w"
];
function maybe(x, i) {
    try {
        words.push(x.y.z);
    } catch (e) {
        return e.name;
    }
    if (i > 5) {
        return null;
    }
    return i > 3 ? 4 : words.at(i);
}
console.log(maybe({
    y: {
        z: "z"
    }
}, 1), maybe(null, 1), maybe({
    y: {
        z: "y"
    }
}, 4));
function both(o, x) {
    const inner = (y)=>{
        try {
            y.k.v = 1;
        } catch (e) {
            return e.message;
        }
        return "set";
    };
    try {
        o.n = 5;
    } catch (e) {
        return inner(x) + "; " + e.message;
    }
    try {
        x.k.v = 2;
    } catch (e) {
        return "second " + e.message;
    }
    return inner(x);
}
console.log(both(free, {
    k: {
        v: 0
    }
}));
console.log(both(free, {}));
console.log(both(frozen, {}));
function down(o, k) {
    if (k > 0) {
        const s = down(o, k - 1);
        return s + k;
    }
    try {
        o.n = k;
    } catch (e) {
        return e.name;
    }
    return "end";
}
console.log(down(free, 2), down(frozen, 2));
