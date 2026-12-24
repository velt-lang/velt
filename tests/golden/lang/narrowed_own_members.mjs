class Own {
    map = (n) => n * 2;
    unwrap() {
        return "own";
    }
}
function lengths(ps, qs) {
    if (ps && qs !== null) {
        return ps.map((p) => p.length).join() + ":" + qs.map((q) => q + 1).join();
    }
    return "none";
}
function mapped(o, m, t, r, u, k) {
    return [
        o ? o.map(2) : "-",
        m ? m.map(3) : "-",
        t ? t.map((x) => x + "!").join("") : "-",
        r ? r.map((x) => x + 1).join("") : "-",
        u ? u.map((x) => 1).length : "-",
        k ? k.map(4) + k.unwrap() : "-",
    ].join(" ");
}
let top;
top = ["q"];
if (top) {
    console.log(top.map((x) => x + "?").join());
}
console.log(lengths(["a", "bc"], [1, 2]), lengths(undefined, []));
console.log(mapped({ map: (n) => n + 1 }, { map: (n) => n }, [1, "a"], [1, 2], ["a"], new Own()));
console.log(mapped(undefined, null, undefined, undefined, undefined, undefined));
class Memo {
    p = null;
    n;
    either;
    get(c) {
        this.p = c ? Promise.resolve(1) : Promise.resolve(2);
        return this.p;
    }
    size(c) {
        this.n = c === undefined ? 0 : c.length;
        this.touch();
        return this.n;
    }
    cleared(c) {
        this.n = c ? 1 : 2;
        this.drop();
        return this.n;
    }
    one(c) {
        this.either = c ? 1 : "a";
        return this.either;
    }
    touch() { }
    drop() {
        this.n = undefined;
    }
}
function named(r, k) {
    return (r ? r.map(5) : "-") + ":" + (k ? k.unwrap(6) : "-");
}
console.log(named({ map: (n) => n + 1 }, { unwrap: (n) => n * 2 }), named(undefined, null));
const memo = new Memo();
console.log(await memo.get(true), await memo.get(false), memo.size("abc"), memo.size(undefined));
console.log(memo.cleared(true), memo.one(true), memo.one(false));
function claim(o) {
    return Object.keys(o).join("+");
}
function claims(i) {
    const a = i.locals ? claim(i.locals) : "-";
    const b = i.list !== null && claim(i.list);
    const c = i.o !== null && typeof i.o !== "string" ? claim(i.o) : "-";
    return [a, b, c].join();
}
const locals = { x: 1 };
console.log(claims({ locals, list: [1], o: { a: 1 } }), claims({ locals, list: null, o: "s" }));
console.log(claims({ list: null, o: null }));
