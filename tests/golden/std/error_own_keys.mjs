class Status extends Error {
    status;
    constructor(message, status){
        super(message);
        this.name = "Status";
        this.status = status;
    }
}
class Detailed extends Status {
    detail = [
        "d"
    ];
    constructor(){
        super("detailed", 2);
    }
}
class Named extends Error {
    first = 1;
    name = "Named";
    last = 2;
}
class Coded extends Error {
    code = 7;
}
class Fixed extends Error {
    message = "given by the class";
    k = true;
}
class Sometimes extends Error {
    x = 1;
    constructor(named){
        super("sometimes");
        if (named) {
            this.name = "Sometimes";
        }
    }
}
class Written extends Error {
    constructor(){
        super("written");
        this.name = "Written";
    }
    toJSON() {
        return {
            text: `${this.name}: ${this.message}`
        };
    }
}
class Holder extends Error {
    inner = new Coded("inner");
    none = null;
    left;
}
const errors = [
    new Error("plain"),
    new TypeError("type"),
    new Status("status", 404),
    new Detailed(),
    new Named("named"),
    new Coded("coded"),
    new Fixed(),
    new Sometimes(true),
    new Sometimes(false),
    new Written(),
    new Holder("holder")
];
for (const e of errors){
    const a = e;
    const seen = [];
    for(const k in a){
        seen.push(k);
    }
    console.log(JSON.stringify(e), JSON.stringify(a), Object.keys(a).join(), seen.join());
}
const s = new Status("s", 1);
const n = new Named("n");
console.log(JSON.stringify(s), Object.keys(s), JSON.stringify({
    s,
    all: [
        n
    ]
}), Object.keys(n));
console.log(JSON.stringify(n, [
    "name",
    "last"
]), JSON.stringify({
    error: n
}, null, 1));
const failed = {
    ok: false,
    error: s
};
console.log(JSON.stringify(failed));
const late = new Error("late");
console.log(JSON.stringify(late), Object.keys(late));
late.name = "Late";
console.log(JSON.stringify(late), Object.keys(late), String(late), late.message);
try {
    throw new Detailed();
} catch (e) {
    console.log(JSON.stringify(e), e instanceof Status ? e.message : "");
}
console.log(JSON.stringify(new DOMException("m", "AbortError")));
class Declared extends Error {
    before = 1;
    name;
    after = 2;
    constructor(){
        super("declared");
        this.name = "Declared";
    }
}
class Teller extends Error {
    name = "Teller";
    extra = 1;
    tell() {
        return this.message;
    }
}
class Plain {
    name = "Plain";
    tell() {
        return "plain";
    }
}
console.log(JSON.stringify(new Declared()), Object.keys(new Declared()));
const told = [
    new Teller("told"),
    new Plain()
];
for (const t of told){
    console.log(Object.keys(t), JSON.stringify(t), t.tell(), Object.hasOwn(t, "name"));
}
const any1 = s;
console.log(Object.hasOwn(s, "message"), Object.hasOwn(s, "name"), Object.hasOwn(s, "code"));
console.log(Object.hasOwn(any1, "message"), Object.hasOwn(any1, "stack"), Object.hasOwn(any1, "name"));
console.log(Object.hasOwn(new Coded("c"), "name"), Object.hasOwn(new Error(), "message"));
