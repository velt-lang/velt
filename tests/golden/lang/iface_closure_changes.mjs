class Impl {
    name = "impl";
    count = 0;
    mounted = [];
    gone = [];
    onMounted(f) {
        this.mounted.push(f);
    }
    onGone(f) {
        this.gone.push(f);
        this.count++;
    }
    now(f) {
        for(let i = 0; i < this.gone.length && i < 5; i++){
            f(this.count);
        }
        this.count += 100;
        f(this.count);
        return this.count;
    }
    run() {
        for (const f of this.mounted){
            f();
        }
        for (const f of this.gone){
            f();
        }
        this.mounted = [];
        this.gone = [];
    }
}
function component(setup) {
    const c = new Impl();
    const render = setup(c);
    c.run();
    return `${render()} ${c.count} ${c.name}`;
}
const seen = [];
console.log(component((ctx)=>{
    ctx.onMounted(()=>{
        seen.push("mounted");
        ctx.onGone(()=>seen.push(`gone ${ctx.count}`));
    });
    return ()=>"kept";
}));
console.log(component((ctx)=>{
    ctx.onGone(()=>seen.push("first"));
    const n = ctx.now((k)=>{
        ctx.count += 1;
        ctx.name = `now ${k}`;
        ctx.onGone(()=>seen.push(`during ${k}`));
    });
    return ()=>`now ${n}`;
}));
console.log(component((ctx)=>{
    ctx.onMounted(()=>ctx.onMounted(()=>ctx.onGone(()=>seen.push("nested"))));
    return ()=>"nested";
}));
function both(a, b) {
    a.onMounted(()=>b.onGone(()=>seen.push(b.name)));
}
const one = new Impl();
both(one, one);
one.run();
console.log(seen.join());
const kept = [];
class Reader {
    label = "a";
    n = 0;
    run(f) {
        const before = `${this.label}${this.n}`;
        f();
        return `${before} ${this.label}${this.n}`;
    }
    later(f) {
        kept.push(f);
    }
    add(n) {
        this.n += n;
    }
}
function reads(r) {
    console.log(r.run(()=>r.add(2)));
    console.log(r.run(()=>{
        r.label = "b";
    }));
    console.log(r.run(()=>r.later(()=>r.add(10))));
    r.later(()=>{
        r.label += "!";
    });
    for (const f of kept)f();
    console.log(r.run(()=>{}));
}
reads(new Reader());
kept.length = 0;
