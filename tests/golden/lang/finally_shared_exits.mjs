// check: no leaks
// Every way out of a `try` through its `finally` blocks, nested, with `await`, in generators, and
// with an error at each call in turn: the exits of one kind share the blocks (#6786).
let n = 0;
let at = 0;
let log = [];
function t(s) {
    n++;
    if (n === at) {
        throw new Error("@" + s);
    }
    return s;
}
const later = async (s) => {
    await null;
    return t(s);
};
function mk(s) {
    return { a: t(s), l: [s] };
}
function rets(k) {
    const own = mk("own");
    try {
        try {
            if (k === 1) {
                return "r1" + t("x1");
            }
            if (k === 2) {
                return own.a;
            }
            if (k === 3) {
                const z = mk("z");
                return z.a + z.l.length;
            }
            log.push(t("body"));
        }
        finally {
            const f = [t("f1"), t("f2")];
            log.push(f.join());
            if (k === 4) {
                return "override";
            }
        }
    }
    catch (e) {
        log.push("c" + e.message);
        if (k === 5) {
            throw e;
        }
        return "caught" + own.l.length;
    }
    finally {
        log.push(t("g1"));
        if (k === 6) {
            try {
                return "g-ret";
            }
            finally {
                log.push(t("deep"));
            }
        }
    }
    return "end" + own.a;
}
function num(k) {
    let i = 0;
    try {
        if (k === 1) {
            return i;
        }
        if (k === 2) {
            return i + 5;
        }
        t("n");
        return i;
    }
    finally {
        i = 100;
        log.push(t("fin") + i);
    }
}
function flag(k) {
    try {
        if (k === 1) {
            return true;
        }
        if (k === 2) {
            return undefined;
        }
        t("q");
        return false;
    }
    finally {
        t("fl");
    }
}
function voids(k) {
    const s = mk("s");
    try {
        if (k === 1) {
            return;
        }
        log.push(s.a);
        if (k === 2) {
            return;
        }
        t("v");
    }
    finally {
        log.push(t("vf"));
    }
    log.push("after");
}
function loops(k) {
    let out = "";
    outer: for (let i = 0; i < 3; i++) {
        const row = mk("row" + i);
        try {
            for (const c of ["a", "b", "c"]) {
                const cell = [t(c)];
                try {
                    if (c === "b" && k === 1) {
                        continue;
                    }
                    if (c === "b" && k === 2) {
                        break;
                    }
                    if (c === "b" && k === 3) {
                        continue outer;
                    }
                    if (c === "b" && k === 4) {
                        break outer;
                    }
                    if (c === "b" && k === 5) {
                        return out + cell[0];
                    }
                    out += cell.join();
                }
                catch (e) {
                    out += "!";
                    if (k === 6) {
                        break outer;
                    }
                }
                finally {
                    out += t("|");
                    if (k === 7 && c === "b") {
                        break;
                    }
                    if (k === 8 && c === "b") {
                        continue outer;
                    }
                }
            }
            out += row.a;
        }
        catch (e) {
            out += "E" + e.message;
            if (k === 9) {
                throw new Error("re" + t("throw"));
            }
        }
        finally {
            out += t(";") + row.l.length;
        }
    }
    return out;
}
// moves: what is owned differs between the exits
function moves(k) {
    const kept = [];
    const a = mk("a");
    let b = mk("b");
    let c;
    try {
        kept.push(a);
        t("m1");
        if (k === 1) {
            b = null;
        }
        c = mk("c");
        t("m2");
        kept.push(c);
        if (k === 2) {
            return kept.map((x) => x.a).join();
        }
        b = mk("b2");
        t("m3");
        kept.push(b);
    }
    finally {
        log.push(kept.length + (b ? b.a : "-") + t("mf"));
        b = null;
        kept.push(mk("extra"));
    }
    return kept.map((x) => x.a).join("+");
}
async function as(k) {
    const own = mk("own");
    for (let i = 0; i < 2; i++) {
        const it = [await later("it" + i)];
        try {
            try {
                if (k === 1) {
                    return await later("ar");
                }
                if (k === 2) {
                    continue;
                }
                if (k === 3) {
                    break;
                }
                log.push(await later("ab"), t("ac"));
            }
            finally {
                const w = await later("af");
                log.push(w + it.length);
                if (k === 4) {
                    return "aover";
                }
                await later("af2");
            }
        }
        catch (e) {
            log.push("ac" + e.message + (await later("ah")));
            if (k === 5) {
                throw e;
            }
        }
        finally {
            log.push(await later("ag") + own.l.length);
        }
    }
    return own.a + (await later("end"));
}
async function* ag(k) {
    const h = mk("h");
    try {
        yield h.a;
        if (k === 1) {
            return;
        }
        try {
            yield await later("g2");
            yield t("g3");
        }
        finally {
            log.push("gf" + h.l.length);
            await null;
        }
    }
    finally {
        log.push("gg");
    }
}
function* sg(k) {
    const h = mk("h");
    try {
        try {
            yield h.a;
            if (k === 1) {
                return;
            }
            yield t("s2");
        }
        finally {
            log.push("sf" + h.l.length);
        }
        yield t("s3");
    }
    catch (e) {
        yield "gc" + e.message;
    }
    finally {
        log.push("sg");
    }
}
function walk(k) {
    let o = "";
    for (const x of sg(k)) {
        o += x;
        if (k === 2) {
            break;
        }
        if (k === 3) {
            return o;
        }
        t("w");
    }
    if (k === 4) {
        const g = sg(k);
        g.next();
        for (const y of g) {
            o += y;
            break;
        }
    }
    return o;
}
async function awalk(k) {
    let o = "";
    for await (const x of ag(k)) {
        o += x;
        if (k === 2) {
            break;
        }
        t("aw");
    }
    return o;
}
class Res {
    name;
    constructor(name) {
        this.name = name;
        t("ctor" + name);
    }
    close() {
        log.push("close" + this.name);
        t("cl" + this.name);
    }
}
function resources(k) {
    const a = new Res("a");
    try {
        const b = new Res("b");
        try {
            const c = new Res("c");
            try {
                if (k === 1) {
                    return t("use");
                }
                if (k === 2) {
                    throw new TypeError("mine");
                }
                return c.name + t("ok");
            }
            finally {
                c.close();
            }
        }
        finally {
            b.close();
        }
    }
    finally {
        a.close();
    }
}
const nested = (k) => {
    const f = () => {
        try {
            return t("i1");
        }
        finally {
            log.push(t("i2"));
        }
    };
    try {
        return f() +
            [1, 2]
                .map((x) => {
                try {
                    return t("m" + x);
                }
                finally {
                    if (k === 1) {
                        t("mm");
                    }
                }
            })
                .join();
    }
    finally {
        log.push(f());
    }
};
const cases = [
    ["rets", 6, rets],
    ["num", 3, num],
    ["flag", 3, flag],
    ["voids", 3, voids],
    ["loops", 9, loops],
    ["moves", 2, moves],
    ["as", 5, as],
    ["walk", 4, walk],
    ["awalk", 2, awalk],
    ["resources", 2, resources],
    ["nested", 1, nested],
];
for (const [name, ks, f] of cases) {
    for (let k = 0; k <= ks; k++) {
        for (let i = 0; i < 200; i++) {
            at = i;
            n = 0;
            log = [];
            let r = "";
            try {
                r = String(await f(k));
            }
            catch (e) {
                r = "threw " + e.message;
            }
            const used = n;
            at = 0;
            console.log(name, k, i, r, log.join(";"));
            if (i > used) {
                break;
            }
        }
    }
}
