// The Node twin of tests/golden/lang/any_call_defaults.velt; its .out is what Node 22 prints.
const log = [];
function side(v) {
    log.push("side" + v);
    return v;
}
class C {
    base = 3;
    toString(r = 10) {
        return "c" + r;
    }
    m(a, b = a * 2, c = "z" + this.base) {
        return `${a},${b},${c}`;
    }
    e(x = side(1), y = "y") {
        return x + y;
    }
    valueOf(k = 7) {
        return 40 + k;
    }
    toJSON(key = "dflt") {
        return "j" + key;
    }
    r(a = 1, ...xs) {
        return a + ":" + xs.join("+");
    }
    async am(x = 4) {
        return x + 1;
    }
}
class D extends C {
    toString(r = 20) {
        return "d" + r;
    }
}
async function main() {
    const c = new C();
    console.log(String(c), c.toString(), `${c}`, c.toString(undefined), c.toString(5));
    console.log(c.m(1), c.m(1, undefined, "q"), c.m(2, 3));
    console.log(c.e(), c.e(9), c.e(undefined, "!"), log.join(","));
    console.log(c + 1, c.valueOf(), JSON.stringify({ v: c }), c.toJSON());
    console.log(await c.am(), await c.am(undefined), await c.am(1));
    console.log(c.r(), c.r(5), c.r(undefined, 2, 3), c.r(6, 7));
    const d = new D();
    console.log(String(d), d.toString(), `${d}`, d.valueOf());
    const typed = new C();
    console.log(typed.toString(), typed.e(), log.join(","));
}
main();
