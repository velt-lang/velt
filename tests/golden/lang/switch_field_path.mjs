class Machine {
    state = { kind: "idle" };
    start() {
        this.state = { kind: "run", n: 1 };
    }
    step() {
        switch (this.state.kind) {
            case "idle":
                this.start();
                return this.state.kind;
            case "run":
                this.state = { kind: "done", out: "out" + this.state.n };
                return this.state.kind;
            case "done":
                return this.state.out;
        }
    }
    watch() {
        switch (this.state.kind) {
            case "idle": {
                this.start();
                const s = this.state;
                return s.kind + `${this.state.kind}`;
            }
            default:
                return "other " + this.state.kind;
        }
    }
}
const m = new Machine();
console.log(m.step(), m.step(), m.step(), new Machine().watch());
function through(b) {
    let r = "";
    switch (b.s.kind) {
        case "idle":
            b.s = { kind: "run", n: 5 };
        case "run":
            r += b.s.kind;
            break;
        case "done":
            r += b.s.out;
    }
    return r + b.s.kind;
}
function rest(b) {
    if (b.s.kind === "idle") {
        return "idle";
    }
    switch (b.s.kind) {
        case "run":
            b.s.n += 2;
            b.s.n++;
            return "n" + b.s.n;
        case "done":
            return b.s.out;
    }
}
function next(b) {
    switch (b.s.kind) {
        case "run":
            return { ...b.s, n: b.s.n + 1 };
        case "done":
            return b.s;
        default:
            return { kind: "run", n: 0 };
    }
}
function left(b) {
    switch (b.s.kind) {
        case "idle":
        case "run":
            return "x" + b.s.kind;
    }
    return b.s.out;
}
const all = () => [{ kind: "idle" }, { kind: "run", n: 1 }, { kind: "done", out: "!" }];
for (const f of [through, rest, left]) {
    console.log(all().map((s) => f({ s })).join());
}
console.log(JSON.stringify(all().map((s) => next({ s }))));
function reduce(e) {
    switch (e.action.type) {
        case "add": {
            const p = e.action.payload;
            return p.n + e.action.payload.n;
        }
        case "set": {
            const { payload } = e.action;
            return payload.length + [e.action.payload].map((s) => s.length)[0];
        }
        default:
            return 0;
    }
}
console.log(reduce({ action: { type: "add", payload: { n: 2 } } }), reduce({ action: { type: "set", payload: "abc" } }), reduce({ action: { type: "del" } }));
function kinds(o) {
    let r = "";
    switch (o.w) {
        case "a":
            r = "A";
            break;
        case "b":
            r = "B";
            break;
        default:
            r = o.w.toFixed(1);
    }
    switch (typeof o.v) {
        case "string":
            return r + o.v.toUpperCase();
        case "number":
            return r + o.v.toFixed(1);
        case "boolean":
            return r + (o.v ? "T" : "F");
        default:
            return r + String(o.v);
    }
}
console.log(kinds({ v: "a", w: "a" }), kinds({ v: 1, w: "b" }), kinds({ v: true, w: 3 }), kinds({ v: null, w: 4 }));
class Holder {
    st = { kind: "a", n: 1 };
    to(s) {
        this.st = s;
    }
}
function text(x) {
    return JSON.stringify(x);
}
function changed(o) {
    switch (o.st.kind) {
        case "a":
        case "b": {
            o.to({ kind: "c", l: [2] });
            const x = o.st;
            console.log(o.st);
            return x.kind + text(o.st);
        }
        default:
            return "d";
    }
}
function others(o) {
    switch (o.st.kind) {
        case "c":
            return "c";
        default: {
            const x = o.st;
            return x.kind === "a" ? "n" + x.n : x.s;
        }
    }
}
console.log(changed(new Holder()), others(new Holder()));
// Where the argument tells a type parameter, too, the field is read as it is.
function same(x) {
    return x;
}
function both(a, b) {
    return [a, b];
}
function maybe(x) {
    return x;
}
class Cell {
    v;
    constructor(v) {
        this.v = v;
    }
}
function told(o, by) {
    switch (o.st.kind) {
        case "c":
            return;
        default:
            console.log(both(o.st, by).length, both(by, o.st).length);
            o.to(by);
            console.log(same(o.st), maybe(o.st), new Cell(o.st).v, structuredClone(o.st));
    }
}
function toldOne(o, by) {
    switch (o.st.kind) {
        case "a": {
            const [first, k] = [o.st, 1];
            console.log(same(o.st).n + new Cell(o.st).v.n + both(o.st, o.st)[1].n + first.n + k);
            o.to(by);
            const [x, y] = [o.st, 1];
            console.log(x, y, same(o.st), maybe(o.st), new Cell(o.st).v);
        }
    }
}
told(new Holder(), { kind: "c", l: [3] });
toldOne(new Holder(), { kind: "b", s: "by" });
