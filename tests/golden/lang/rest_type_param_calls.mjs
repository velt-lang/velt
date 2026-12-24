// check: no leaks
// A function value whose rest parameter is a type parameter (`f: (...args: A) => R`, #943) is
// called with a spread of an `A`, and a closure takes one (`(...args: A): R => …`): what `A` is
// at an instantiation, a tuple's elements each a parameter of its own or an array.
class Item {
    name;
    constructor(name) {
        this.name = name;
    }
}
function apply(f, ...args) {
    return f(...args);
}
const item = new Item("i");
const pushed = apply((x, list) => {
    list.push(x);
    return x;
}, item, []);
console.log(apply((a, b) => b + a, 1, "x"), apply(() => 5), pushed === item);
function memoize(f) {
    const cache = new Map();
    return (...args) => {
        const key = JSON.stringify(args);
        const known = cache.get(key);
        if (known !== undefined) {
            return known;
        }
        const value = f(...args);
        cache.set(key, value);
        return value;
    };
}
let calls = 0;
const area = memoize((w, h) => {
    calls++;
    return w * h;
});
console.log(area(2, 3), area(2, 3), area(3, 2), calls);
// The arguments read as an array.
const traced = (name, f) => (...args) => {
    console.log(`${name}(${args.map((a) => JSON.stringify(a)).join(", ")})`, args.length);
    return f(...args);
};
console.log(traced("join", (xs, sep) => xs.join(sep))(["a", "b"], "-"));
console.log(traced("none", () => 3)());
const sum = traced("sum", (...n) => n.reduce((a, b) => a + b, 0));
console.log(sum(1, 2, 3), sum());
// After fixed parameters.
function partial(f, a) {
    return (...rest) => f(a, ...rest);
}
console.log(partial((a, b, c) => `${a}${b}${c}`, 1)("x", true));
// A class's type parameter.
class Signal {
    listeners = new Set();
    on(listener) {
        this.listeners.add(listener);
        return () => {
            this.listeners.delete(listener);
        };
    }
    emit(...args) {
        for (const listener of this.listeners) {
            listener(...args);
        }
    }
    twice(...args) {
        this.emit(...args);
        this.emit(...args);
    }
}
const moved = new Signal();
const off = moved.on((x, i) => console.log("moved", x + 1, i.name));
moved.on((x) => console.log("x", x));
moved.twice(1, item);
off();
moved.emit(2, item);
const closed = new Signal();
closed.on(() => console.log("closed"));
closed.emit();
const numbers = new Signal();
numbers.on((...n) => console.log(n));
numbers.emit(1, 2, 3);
numbers.emit();
async function retry(f, n, ...args) {
    for (let i = 1;; i++) {
        try {
            return await f(...args);
        }
        catch (e) {
            if (i >= n) {
                throw e;
            }
        }
    }
}
let tries = 0;
const slow = async (s, k) => {
    if (++tries < 3) {
        throw new Error("no " + tries);
    }
    return s.repeat(k);
};
console.log(await retry(slow, 5, "ab", 2), tries);
tries = 0;
await retry(slow, 2, "x", 1).catch((e) => console.log(e.message));
// Evaluated once and in order.
let order = "";
const note = (s) => {
    order += s;
    return s;
};
const pair = () => {
    order += "p";
    return ["a", "b"];
};
function call(f, args) {
    return f()(...args());
}
call(() => {
    order += "f";
    return (a, b) => {
        order += "!" + a + b;
    };
}, pair);
apply((a, b) => {
    order += "|" + a + b;
}, note("1"), note("2"));
console.log(order);
export {};
