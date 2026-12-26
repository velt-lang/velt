class S extends Error {
    stack = "mine";
}
class A extends Error {
    cause = null;
}
class U extends Error {
    cause = 1;
}
class O extends Error {
    cause;
    constructor(m, cause){
        super(m), this.cause = cause;
    }
}
class G extends Error {
    cause;
    constructor(m, cause){
        super(m), this.cause = cause;
    }
}
class N extends Error {
    cause;
    constructor(m, cause){
        super(m), this.cause = cause;
    }
}
class Sub extends N {
    extra = 2;
}
function show(e) {
    const c = e.cause;
    console.log(e.message, c instanceof Error ? c.message : c);
}
const s = new S("s");
s.stack = "z";
console.log(s.stack);
const a = new A("a");
show(a);
const ae = a;
ae.cause = new Error("set");
show(a);
console.log(a.cause === ae.cause, a.cause?.message);
ae.cause = null;
show(a);
console.log(a.cause);
const u = new U("u");
show(u);
const ue = u;
ue.cause = "str";
show(u);
console.log(u.cause);
show(new O("o", {
    code: 4
}));
show(new G("g", [
    1,
    2
]));
show(new G("g", null));
show(new N("n"));
show(new N("n", new Error("nn")));
show(new Sub("sub", new Error("subn")));
const list = [
    a,
    u,
    new Error("plain", {
        cause: "pc"
    }),
    new Sub("q")
];
for (const x of list){
    show(x);
}
class Given extends Error {
    cause;
    constructor(m, c){
        super(m);
        this.cause = c;
    }
}
const given = new Given("given", new Error("why"));
if (given.cause instanceof Error) {
    console.log(given.cause.message);
}
