class Reads {
    read;
    constructor(read){
        this.read = read;
    }
    peek() {
        return this.read();
    }
    get now() {
        return this.read();
    }
    maybe(go) {
        return go ? this.read() : null;
    }
    later() {
        return ()=>this.read();
    }
    same(k) {
        return this.read();
    }
    each(f) {
        f(this.read());
        return 1;
    }
}
class Quiet {
    v;
    constructor(v){
        this.v = v;
    }
    peek() {
        return this.v;
    }
    get now() {
        return this.v;
    }
    maybe(go) {
        return go ? this.v : null;
    }
    later() {
        return ()=>this.v;
    }
    same(k) {
        return this.v;
    }
    each(f) {
        f(this.v);
        return 1;
    }
}
class Both {
    a;
    b;
    constructor(a, b){
        this.a = a;
        this.b = b;
    }
    left() {
        return this.a();
    }
    right() {
        return this.b();
    }
}
function tried(what, f) {
    try {
        console.log(what, f());
    } catch (e) {
        console.log(what, "throws", e.message);
    }
}
function all(name, ms) {
    for (const m of ms){
        tried(name + " peek", ()=>m.peek());
        tried(name + " now", ()=>m.now);
        tried(name + " maybe", ()=>m.maybe(false));
        tried(name + " maybe", ()=>m.maybe(true));
        tried(name + " later", ()=>m.later()());
        tried(name + " same", ()=>m.same(3));
        tried(name + " each", ()=>m.each((v)=>{
                console.log("got", v);
            }));
    }
}
const none = new Reads(()=>{
    throw new Error("none");
});
all("string", [
    none,
    new Reads(()=>"b"),
    new Quiet("q")
]);
all("number", [
    none,
    new Reads(()=>7)
]);
all("boolean", [
    new Quiet(true),
    none
]);
all("big", [
    none,
    new Quiet({
        a: 1,
        b: "two",
        c: [
            3
        ]
    })
]);
all("union", [
    none,
    new Reads(()=>1)
]);
const pairs = [
    new Both(()=>{
        throw new Error("left");
    }, ()=>2),
    new Both(()=>"l", ()=>{
        throw new Error("right");
    }),
    new Both(()=>{
        throw new Error("l");
    }, ()=>{
        throw new Error("r");
    }),
    new Both(()=>"x", ()=>1)
];
for (const p of pairs){
    tried("left", ()=>p.left());
    tried("right", ()=>p.right());
}
