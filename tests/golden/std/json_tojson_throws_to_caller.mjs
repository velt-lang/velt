class Part {
    name;
    constructor(name){
        this.name = name;
    }
    toJSON() {
        if (this.name === "bad") {
            throw new RangeError(`no ${this.name}`);
        }
        if (this.name === "text") {
            throw "a text";
        }
        return this.name;
    }
}
class Failure extends Error {
    code;
    constructor(message, code){
        super(message), this.code = code;
    }
}
class Late extends Part {
    toJSON() {
        throw new Failure("late", 7);
    }
}
function save(v) {
    return JSON.stringify(v);
}
function written(parts) {
    const text = save({
        parts
    });
    return text.length;
}
function attempt(f) {
    try {
        console.log(f());
    } catch (e) {
        if (e instanceof Failure) {
            console.log("failure", e.message, e.code);
        } else if (e instanceof Error) {
            console.log("caught", e.name, e.message);
        } else {
            console.log("caught", e);
        }
    }
}
attempt(()=>save(new Part("ok")));
attempt(()=>save(new Part("bad")));
attempt(()=>save([
        1,
        {
            p: new Part("text")
        }
    ]));
attempt(()=>written([
        new Part("a"),
        new Part("b")
    ]));
attempt(()=>written([
        new Part("a"),
        new Part("bad")
    ]));
attempt(()=>save(new Late("x")));
class Sender {
    sent = 0;
    send(p) {
        const text = JSON.stringify(p, null, 2);
        this.sent++;
        return text;
    }
}
const sender = new Sender();
attempt(()=>sender.send(new Part("ok")));
attempt(()=>sender.send(new Late("x")));
console.log(sender.sent);
const texts = (parts)=>parts.map((p)=>JSON.stringify(p));
attempt(()=>texts([
        new Part("a")
    ]).join());
attempt(()=>texts([
        new Part("a"),
        new Part("bad")
    ]).join());
function* each(parts) {
    for (const p of parts){
        yield JSON.stringify(p);
    }
}
attempt(()=>[
        ...each([
            new Part("a"),
            new Part("bad")
        ])
    ].length);
const parts = [
    new Part("bbb"),
    new Part("a")
];
parts.sort((a, b)=>JSON.stringify(a).length - JSON.stringify(b).length);
class Label {
    part;
    constructor(part){
        this.part = part;
    }
    toString() {
        return JSON.stringify(this.part);
    }
}
console.log(save(parts), String(new Label(parts[0])));
async function store(p) {
    return save(p);
}
async function main() {
    console.log(await store(new Part("ok")));
    try {
        await store(new Late("x"));
    } catch (e) {
        console.log(e instanceof Failure ? e.code : e);
    }
}
main();
