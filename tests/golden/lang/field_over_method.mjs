class Base {
    log = [];
    constructor(){
        this.log.push(`made ${this.step(1, "a")}`);
    }
    step(n, s) {
        return `base ${n}${s}`;
    }
    note(m) {
        this.log.push(`note ${m}`);
    }
    run() {
        this.note("r");
        return `${this.step(2, "b")}`;
    }
}
class Few extends Base {
    k = 10;
    step = (n)=>n + this.k;
}
class None extends Base {
    notes = 0;
    step = ()=>"none";
    note = (m)=>++this.notes;
}
class Deep extends Few {
    k = 20;
    both() {
        return `${super.run()} ${this.step(1)}`;
    }
}
class Again extends Few {
    step = (n)=>-n;
}
class Cell {
    v;
    constructor(v){
        this.v = v;
    }
    get() {
        return this.v;
    }
    map(f) {
        return f(this.get());
    }
}
class Counted extends Cell {
    reads = 0;
    get = ()=>{
        this.reads++;
        return this.v;
    };
}
class Say {
    say(a) {
        return `base ${a}`;
    }
    count(...a) {
        return a.length;
    }
    twice(a = 2) {
        return a * 2;
    }
    all() {
        return `${this.say()} ${this.say(2)} ${this.count(1, 2)} ${this.twice()} ${this.twice(5)}`;
    }
}
class Said extends Say {
    say = (a)=>`mine ${a}`;
    count = (...a)=>a.length * 10;
    twice = (a = 2)=>a * 200;
}
class Square {
    area() {
        return 4;
    }
    name() {
        return "square";
    }
}
class Named extends Square {
    name;
    constructor(name){
        super(), this.name = name;
    }
}
class Broken extends Square {
    area = ()=>{
        throw new Error("no area");
    };
}
class Mine extends Error {
    toString = ()=>"mine";
}
class Loader {
    async load(n) {
        return n;
    }
    async twice() {
        return await this.load(2) * 2;
    }
}
class More extends Loader {
    load = async (n)=>n + 10;
}
class Off extends Loader {
    load = async ()=>{
        throw new Error("off");
    };
}
function through(b) {
    return `${b.run()}, ${b.step(5, "z")}, ${b.log.join(" ")}`;
}
function show(s) {
    return `${s.name()} ${s.area()}`;
}
function message(e) {
    return e instanceof Error ? e.message : "?";
}
async function main() {
    console.log(through(new Base()));
    console.log(through(new Few()));
    const none = new None();
    console.log(through(none), none.notes);
    console.log(through(new Deep()), new Deep().both());
    console.log(through(new Again()));
    const f = new Few();
    f.step = (n)=>n * 100;
    console.log(through(f), f.step(2));
    console.log(new Say().all(), "|", new Said().all());
    console.log(new Said().say(), new Said().say(3), new Said().count(), new Said().count(1));
    const c = new Counted("s");
    console.log(c.map((x)=>x + "!"), c.get(), c.reads);
    console.log(show(new Square()), show(new Named(()=>"named")));
    try {
        show(new Broken());
    } catch (e) {
        console.log(message(e));
    }
    console.log(String(new Mine("x")), `${new Mine("y")}`);
    console.log(await new Loader().twice(), await new More().twice());
    try {
        await new Off().twice();
    } catch (e) {
        console.log(message(e));
    }
}
main();
