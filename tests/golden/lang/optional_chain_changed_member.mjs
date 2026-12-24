const make = (s)=>({
        name: "a name for " + s,
        sub: {
            note: "a note for " + s
        },
        call: (x)=>s + x
    });
let current;
function clear() {
    current = undefined;
}
function kept() {
    current = make("kept");
    if (typeof current === "number") {
        return "number";
    }
    const note = current?.sub?.note ?? "none";
    return `${note} ${current?.call(3)} ${current?.name.toUpperCase()} ${current?.name[0]} ${current?.name[99]}`;
}
function cleared() {
    current = make("cleared");
    if (typeof current === "number") {
        return "number";
    }
    clear();
    return current?.name ?? "none";
}
function clearedInside() {
    current = make("inside");
    if (typeof current === "number") {
        return "number";
    }
    return current?.name.concat((clear(), "!"), String(current === undefined)) ?? "none";
}
class Holder {
    value = null;
    text = {};
    set(value) {
        this.value = value;
    }
    name() {
        if (typeof this.value === "number" || Array.isArray(this.value)) {
            return "other";
        }
        return this.value?.name ?? "null";
    }
    note() {
        if (typeof this.value === "number") {
            return "number";
        }
        const v = this.value;
        return Array.isArray(v) ? v[0] ?? "empty" : v?.sub?.note ?? "null";
    }
    called() {
        return typeof this.text.of === "string" ? this.text.of : this.text.of?.call(1) ?? "no text";
    }
}
console.log(kept());
console.log(cleared());
console.log(clearedInside());
const h = new Holder();
const values = [
    null,
    4,
    make("h"),
    [
        "s"
    ],
    []
];
for (const v of values){
    h.set(v);
    console.log(h.name(), "|", h.note());
}
console.log(h.called());
h.text.of = "text";
console.log(h.called());
h.text.of = make("text");
console.log(h.called());
let hook = null;
function tryHook() {
    try {
        hook?.();
        return "no hook";
    } catch (e) {
        return e.message;
    }
}
console.log(tryHook());
hook = ()=>{
    throw new Error("hooked");
};
console.log(tryHook());
