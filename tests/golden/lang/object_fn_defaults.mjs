// The Node twin of tests/golden/lang/object_fn_defaults.velt; its .out is what Node 22 prints.
const logger = {
    info(m, level = 1) {
        console.log(m, level);
    },
};
function run(l) {
    l.info("run", 2);
}
class Holder {
    l;
    constructor(l) {
        this.l = l;
    }
    go() {
        this.l.info("held", 3);
    }
}
// Nothing leaves this one's parameter out.
const plain = {
    info(m, level = 1) {
        console.log("plain", m, level);
    },
};
run(plain);
new Holder(plain).go();
run(logger);
new Holder(logger).go();
logger.info("direct");
const short = logger;
short.info("short");
const loose = logger;
loose.info("loose");
loose.info("loose", 7);
const logs = [logger, plain];
logs.forEach((l, i) => l.info("list", i));
// Beside other functions, and replaced by one.
const math = {
    inc(x = 1) {
        return x + 1;
    },
};
const fns = [math.inc, (x) => x];
console.log(fns.map((f) => f(4)).join());
let held = math.inc;
held = (x) => 2 * x;
console.log(held(3));
const swapped = {
    f(x = 1) {
        return x;
    },
};
swapped.f = (x) => x * 5;
console.log(swapped.f(2));
class Point {
    x;
    constructor(x) {
        this.x = x;
    }
}
const written = {
    show(x = 7) {
        return `w${x}`;
    },
};
const either = {
    show(x) {
        return `e${x}`;
    },
};
const more = {
    show(x, y, z = undefined) {
        return `m${x}${y ?? "-"}${z === undefined ? "none" : "z"}`;
    },
};
const shows = [written, either, more];
console.log(shows.map((s) => s.show(5)).join(), written.show(), more.show(1, "y"));
const same = [];
const named = {
    of(p) {
        if (p !== undefined) {
            same.push(p);
            p.x++;
        }
        return p === undefined ? "none" : `${p.x}`;
    },
};
const n = named;
const point = new Point(8);
console.log(n.of(point), point.x, same[0] === point, named.of(undefined));
// A default of a declared literal type keeps it, a literal's own type is widened.
const mode = "a";
const kept = "k";
const text = "t";
function pick(m = mode) {
    return m;
}
function only(k = kept) {
    return k;
}
function any(t = text) {
    return t;
}
console.log(pick(), pick("b"), only(), any(), any("other"));
// An arrow's default may use the variables around it.
function around() {
    const step = 3;
    const side = "l";
    const next = (n, by = step) => n + by;
    const at = (s = side) => s;
    const both = (by = step * 2, tag = text) => tag + by;
    return [next(1), next(1, 1), at(), at("r"), both(), both(1, "u")].join();
}
const off = Math.random() > 2 ? 1 : -2;
const twice = (x = off) => x * 2;
console.log(around(), twice(), twice(4));
