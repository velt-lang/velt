// check: no leaks
// Awaits and yields with values alive, an error at each call in turn, generators left early: each
// value is dropped once wherever the function ends.
let n = 0;
let at = 0;
const log = [];
function t(s) {
    n++;
    if (n === at) {
        throw new Error("@" + s);
    }
    return s;
}
const s = async (x) => {
    t("s" + x);
    return x + 1;
};
async function many(m) {
    const a = ["a"];
    let v = await s(a.length);
    const b = { k: t("b"), l: [t("bl")] };
    v += await s(b.l.length);
    if (m === 1) {
        return b.k + v;
    }
    const c = [b, { k: t("c"), l: [] }];
    v += await s(c.length);
    for (const x of c) {
        const y = [x.k + v];
        v += await s(y.length);
        if (m === 2 && v > 9) {
            break;
        }
        try {
            const z = { ...x, k: t("z") };
            v += await s(z.l.length);
            if (m === 3) {
                continue;
            }
        }
        finally {
            const f = [t("f")];
            v += await s(f.length);
        }
    }
    const f = () => a.join() + b.k;
    v += await s(f().length);
    a.push(t("p"));
    const p = Promise.all([s(1), s(2)]);
    v += (await p)[1];
    let q = b;
    v += await s(1);
    q = m === 4 ? null : { k: t("q"), l: a };
    v += await s(2);
    return f() + (q?.k ?? "-") + v;
}
function* gen(m) {
    const a = [t("ga")];
    yield a[0];
    const b = { k: t("gb"), l: a };
    yield b.k;
    for (const x of ["1", "2"]) {
        const c = [x];
        yield c[0] + b.k;
        if (m === 1) {
            return;
        }
    }
    const d = { ...b, k: t("gd") };
    yield d.k;
    try {
        const e = [t("ge")];
        yield e[0];
    }
    finally {
        log.push("fin" + d.l.length);
    }
    yield t("last");
}
async function* agen(m) {
    const a = [t("aa")];
    yield a[0];
    const w = await s(1);
    const b = { k: t("ab"), w };
    yield b.k;
    await s(b.w);
    const c = [b];
    if (m === 1) {
        return;
    }
    yield String(c.length);
    try {
        yield t("ac");
        await s(5);
    }
    finally {
        log.push("af");
    }
}
for (let m = 0; m < 5; m++) {
    for (let i = 0; i < 80; i++) {
        at = i;
        n = 0;
        log.length = 0;
        let r = "";
        try {
            r = await many(m);
        }
        catch (e) {
            r = "threw " + e.message;
        }
        const used = n;
        at = 0;
        console.log("many", m, i, r);
        if (i > used) {
            break;
        }
    }
}
for (const stop of [0, 1, 2, 3, 4, 5, 6, 7]) {
    for (let m = 0; m < 2; m++) {
        for (let i = 0; i < 30; i++) {
            at = i;
            n = 0;
            log.length = 0;
            let r = "";
            try {
                let j = 0;
                for (const x of gen(m)) {
                    r += x;
                    if (++j === stop) {
                        break;
                    }
                }
                j = 0;
                for await (const x of agen(m)) {
                    r += x;
                    if (++j === stop) {
                        break;
                    }
                }
            }
            catch (e) {
                r += "threw " + e.message;
            }
            const used = n;
            at = 0;
            console.log("gen", stop, m, i, r, log.join());
            if (i > used) {
                break;
            }
        }
    }
}
