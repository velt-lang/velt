// Node twin of any_member_union_types.velt.
class Source {
    seen = "";
    listen(o) {
        return typeof o;
    }
    signal(o) {
        return typeof o;
    }
    list(o) {
        return typeof o;
    }
    record(o) {
        return typeof o;
    }
    deep(o) {
        return typeof o;
    }
    set(o) {
        return typeof o;
    }
    pair(o) {
        return typeof o;
    }
    rest(...o) {
        return o.length;
    }
    async later(o) {
        return typeof o;
    }
    give() {
        return "given";
    }
    get got() {
        return "got";
    }
    set put(x) {
        this.seen = typeof x;
    }
}
class Below extends Source {
}
class Other {
    take(o) {
        return typeof o;
    }
}
class Maker {
    make() {
        return new Other();
    }
}
for (const s of [
    new Source(),
    new Below()
]){
    console.log(s.listen(true), s.listen(), s.listen({
        once: true
    }), s.signal(false));
    console.log(s.list("a"), s.record("b"), s.deep("c"), s.set("d"), s.pair("e"), s.rest("f", "g"));
    s.put = "h";
    console.log(s.give(), s.got, s.seen, await s.later("i"));
}
const m = new Maker();
console.log(m.make().take("j"));
