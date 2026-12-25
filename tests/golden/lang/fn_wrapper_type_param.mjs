// A wrapper of a function given back as the function's own type (#6528): `(...a: any[]) => f(...a)`
// cast to the type parameter, as `memoize`, `debounce` and `once` are written.
function wrap(f) {
    return ((...a) => f(...a));
}
console.log(wrap((x) => x + 1)(2), wrap((s, t = "d") => s + t)("a"));
function memoize(fn) {
    const cache = new Map();
    return ((...args) => {
        const key = JSON.stringify(args);
        if (cache.has(key)) {
            return cache.get(key);
        }
        const r = fn(...args);
        cache.set(key, r);
        return r;
    });
}
let calls = 0;
const square = memoize((x) => {
    calls++;
    return x * x;
});
console.log(square(3), square(3), square(4), calls);
function debounce(fn, ms) {
    let t;
    return function (...args) {
        clearTimeout(t);
        t = setTimeout(() => fn(...args), ms);
    };
}
const said = debounce((n, tag) => console.log("debounced", n, tag), 5);
said(1);
said(2);
said(3, "x");
const reg = {};
function register(name, f) {
    reg[name] = f;
    return ((...a) => reg[name](...a));
}
const up = register("up", (s) => s.toUpperCase());
console.log(up("x"), reg["up"]("y"));
function pair(f) {
    const g = ((...a) => f(...a));
    return [g, f];
}
const [p, q] = pair((s) => s.length);
console.log(p("abc"), q("ab"));
const point = { a: 1 };
const grow = wrap((o) => {
    o.a++;
    return o;
});
console.log(grow(point) === point, point);
const strict = wrap((x) => {
    if (x < 0) {
        throw new RangeError("neg");
    }
    return x;
});
try {
    strict(-1);
}
catch (e) {
    console.log(e.message);
}
function retry(f) {
    return (async (...a) => {
        try {
            return await f(...a);
        }
        catch {
            return await f(...a);
        }
    });
}
let tries = 0;
const twice = retry(async (x) => {
    if (tries++ === 0) {
        throw new Error("once");
    }
    return x * 2;
});
console.log(await twice(4), tries);
export {};
