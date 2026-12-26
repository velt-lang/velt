// The Node twin of tests/golden/lang/any_member_lengths.velt; its .out is what Node 22 prints.
class Base {
    id = 7;
    name = "base";
    #hidden = 1;
    get size() {
        return this.id * 2;
    }
    set size(n) {
        this.id = n / 2;
    }
    describe() {
        return `${this.name}/${this.#hidden}`;
    }
}
class Sub extends Base {
    tags = [
        "x"
    ];
    extra;
    get label() {
        return "label " + this.name;
    }
    static made() {
        return 3;
    }
    describe() {
        return "sub " + super.describe();
    }
    toString() {
        return "Sub!";
    }
}
function row() {
    return {
        a: 1,
        ab: "two",
        abc: true,
        abcdefg: 7,
        abcdefgh: 8,
        abcdefgi: 80,
        abcdefghi: 9,
        "": "empty",
        "two words": "2w",
        run: (n)=>`ran ${n}`,
        held: (n)=>n + 1,
        constructor_: "c"
    };
}
const names = [
    "a",
    "ab",
    "abc",
    "abd",
    "abcdefg",
    "abcdefgh",
    "abcdefgi",
    "abcdefgj",
    "abcdefghi",
    "",
    "two words",
    "later",
    "run",
    "held",
    "constructor_",
    "id",
    "name",
    "size",
    "describe",
    "tags",
    "extra",
    "label",
    "made",
    "#hidden",
    "toString",
    "hasOwnProperty",
    "valueOf",
    "nothing",
    "é",
    "abcdefghi".slice(0, 8)
];
function text(v) {
    return typeof v === "function" ? "function" : Array.isArray(v) ? `[${v.join()}]` : String(v);
}
function reads(what, o) {
    const has = [];
    const got = [];
    for (const k of names){
        if (k in o) has.push(k);
        if (k === "toString" || k === "hasOwnProperty" || k === "valueOf") continue;
        const v = o[k];
        if (v !== undefined && typeof v !== "function") got.push(`${k}=${text(v)}`);
    }
    console.log(what, "has", has.join("|"));
    console.log(what, "got", got.join("|"));
    console.log(what, "keys", Object.keys(o).join("|"), Reflect.ownKeys(o).length);
}
function writes(what, o, values) {
    for (const k of Object.keys(values)){
        o[k] = values[k];
    }
    console.log(what, "wrote", Object.keys(values).map((k)=>`${k}=${text(o[k])}`).join("|"));
}
function calls(what, o, ks) {
    for (const k of ks){
        try {
            console.log(what, "call", k, text(o[k](4)));
        } catch (e) {
            console.log(what, "call", k, e instanceof TypeError);
        }
    }
}
const r = row();
reads("row", r);
writes("row", r, {
    a: 10,
    abcdefgh: 88,
    abcdefgi: 81,
    "": "still",
    later: 5,
    held: "text"
});
reads("row", r);
calls("row", r, [
    "run",
    "ab",
    "held",
    "nothing"
]);
console.log("row delete", delete r.later, "later" in r, delete r.nothing);
const s = new Sub();
reads("sub", s);
writes("sub", s, {
    id: 21,
    name: "n",
    size: 10,
    extra: "e"
});
reads("sub", s);
console.log("sub call", s.describe(), s.toString());
try {
    s.made();
} catch (e) {
    console.log("sub made", e instanceof TypeError);
}
const asBase = new Sub();
console.log("base call", asBase.describe());
reads("base", asBase);
const seen = [];
const p = new Proxy(row(), {
    get (t, k) {
        seen.push("get " + String(k));
        return t[k];
    },
    has (t, k) {
        seen.push("has " + String(k));
        return k in t;
    },
    set (t, k, v) {
        seen.push("set " + String(k));
        t[k] = v;
        return true;
    }
});
console.log("abcdefgh" in p, "abcdefgj" in p, p.abcdefgi, p.nothing);
p.abcdefghi = 90;
console.log(p.abcdefghi, p.run(3), p.held(3));
console.log(seen.join("|"));
