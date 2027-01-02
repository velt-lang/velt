class Part {
    v = 1;
}
class Box {
    n = 0;
    part = new Part();
    xs = [
        1,
        2,
        3
    ];
    run(f) {
        const before = this.n;
        f();
        return before * 100 + this.n;
    }
    both(f) {
        this.n += 1;
        f(this.n);
        this.n += 1;
        f(this.n);
        return `${this.n} ${this.xs.length}`;
    }
    walk(f) {
        const { part } = this;
        let seen = "";
        for (const x of this.xs){
            seen += `${x}`;
            f();
        }
        return `${part.v} ${this.part.v} ${seen} ${this.xs.length}`;
    }
    async later(f) {
        await null;
        f();
        await null;
        return this.n;
    }
    up() {
        this.n += 1;
    }
    async upLater() {
        await null;
        this.n += 10;
    }
}
class Kept {
    value;
    told = [];
    constructor(value){
        this.value = value;
    }
    update(f) {
        this.value = f(this.value);
        for (const t of this.told){
            t();
        }
        return this.value;
    }
    each(f) {
        this.told.push(f);
        f();
    }
}
class Below extends Box {
    twice() {
        return this.run(()=>{
            this.up();
            this.up();
        });
    }
}
function use(box, f) {
    f(box);
    return box.n;
}
class Rows {
    all = [
        {
            name: "first"
        }
    ];
    with(b) {
        const row = this.all[0];
        b.run();
        return `${row.name} ${this.all.length}`;
    }
    just(run) {
        const row = this.all[0];
        run();
        return `${row.name} ${this.all.length}`;
    }
    wipe() {
        this.all = [];
    }
}
class Tree {
    names = [
        "a",
        "b"
    ];
    count = 1;
    bump(t) {
        this.count++;
        return t;
    }
}
class Check {
    tree = new Tree();
}
function inner(tree, words) {
    return words(tree.names[0]).length + tree.count;
}
function outer(tree, words) {
    return inner(tree, words);
}
function handedOn() {
    const c = new Check();
    const t = new Tree();
    return [
        outer(c.tree, (s)=>{
            c.tree.count++;
            return s;
        }),
        outer(t, (s)=>t.bump(s))
    ];
}
async function main() {
    const box = new Box();
    console.log(box.run(()=>box.up()));
    console.log(box.run(()=>{
        box.n = 7;
    }));
    console.log(box.both((n)=>{
        box.xs.push(n);
        box.up();
    }));
    console.log(box.walk(()=>{
        box.part = new Part();
        box.part.v = 5;
        if (box.xs.length < 7) {
            box.xs.push(9);
        }
    }));
    console.log(box.run(()=>{
        [
            1,
            2
        ].forEach(()=>box.up());
    }));
    console.log(await box.later(()=>box.up()), await box.later(()=>{
        void box.upLater();
    }));
    console.log(use(box, (b)=>{
        b.up();
        box.up();
    }));
    const f = ()=>box.run(()=>box.up());
    console.log(f(), f());
    console.log(new Below().twice());
    const names = new Kept([
        "a"
    ]);
    names.each(()=>{
        names.value.push(`${names.value.length}`);
    });
    console.log(names.update((old)=>{
        names.value = [
            "lost"
        ];
        return [
            ...old,
            "b"
        ];
    }).join(), names.value.join());
    const seen = [];
    const log = (b)=>{
        seen.push(`${b.run(()=>{
            b.n = -1;
        })}`);
        return b.n;
    };
    console.log(log(box), box.n, seen.join());
    const rows = new Rows();
    console.log(rows.with({
        run: ()=>rows.wipe()
    }));
    const others = new Rows();
    console.log(others.just(()=>others.wipe()));
    console.log(handedOn());
}
main();
