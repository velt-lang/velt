class Part {
    name;
    constructor(name){
        this.name = name;
    }
}
class Holder {
    part;
    held;
    log = [];
    constructor(part, held){
        this.part = part;
        this.held = held;
    }
    match(arms) {
        const { part, held } = this;
        const { name } = part;
        arms.run();
        return `${name} ${part.name} ${held} ${this.part.name} ${this.held} ${this.log.join()}`;
    }
    async later(arms) {
        const { part } = this;
        await null;
        arms.run();
        await null;
        return `${part.name} ${this.part.name} ${this.log.join()}`;
    }
    swap(name) {
        this.part = new Part(name);
        this.log.push(name);
    }
}
class Owner {
    current = new Holder(new Part("first"), "h".repeat(3));
}
class Bell {
    parts = [];
    arms = [];
    keep(arms) {
        this.arms.push(arms);
        return this.parts.length;
    }
    put(name) {
        this.parts = [
            ...this.parts,
            new Part(name)
        ];
        rung.push(this.parts.map((p)=>p.name).join("+"));
    }
}
const rung = [];
const bells = [];
function keeps(name) {
    const bell = new Bell();
    bell.keep({
        run: ()=>bell.put(name)
    });
    bell.keep({
        run: ()=>take(()=>bell.put(`${name}!`))
    });
    bells.push(...bell.arms);
    bell.arms = [];
}
const take = (f)=>f();
function dropsOwner() {
    const owner = new Owner();
    const it = owner.current;
    return it.match({
        run: ()=>take(()=>{
                it.swap("swapped");
                owner.current = null;
            })
    });
}
function replaces() {
    const box = {
        it: new Holder(new Part("old"), 1)
    };
    const it = box.it;
    const text = it.match({
        run: ()=>{
            it.swap("changed");
            box.it = new Holder(new Part("other"), 2);
        }
    });
    const next = box.it;
    return `${text} / ${next.match({
        run: ()=>take(()=>next.swap("again"))
    })}`;
}
function throughInterface(k) {
    return k.match({
        run: ()=>take(()=>k.swap("seen"))
    });
}
async function main() {
    console.log(dropsOwner());
    console.log(replaces());
    console.log(throughInterface(new Holder(new Part("list"), [
        "a",
        "b"
    ])));
    const h = new Holder(new Part("before"), "x");
    const waiting = h.later({
        run: ()=>take(()=>{
                h.swap("while");
            })
    });
    h.swap("between");
    console.log(await waiting);
    const g = new Holder(new Part("outer"), h);
    console.log(g.held.match({
        run: ()=>take(()=>g.held.swap("inner"))
    }));
    keeps("one");
    keeps("two");
    const others = [
        "three",
        "four"
    ].map((n)=>new Holder(new Part(n), n));
    for (const b of [
        ...bells,
        ...bells
    ]){
        b.run();
    }
    console.log(rung.join(" "), others.map((o)=>o.part.name).join());
}
main();
