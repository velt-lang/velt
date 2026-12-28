// Node twin of field_initializer_wider_promise.velt: prints its .out.

async function three() {
    return 3;
}
async function fails() {
    throw new RangeError("no");
}
const early = Date.now() > 0;
function maybe(there) {
    return there ? three() : null;
}
class Three {
    next() {
        return three();
    }
}
class Queue {
    last = Promise.resolve();
    ran = 0;
    run(job) {
        const next = this.last.then(()=>job(), ()=>job());
        this.last = next.then(()=>undefined, ()=>undefined);
        this.ran++;
        return next;
    }
}
class Holder {
    held;
    constructor(held){
        this.held = held;
    }
}
class Forms {
    own;
    value = three();
    loose = three();
    maybe = Promise.resolve();
    cast = three();
    chosen = early ? three() : Promise.resolve();
    all = [
        Promise.resolve(),
        three(),
        three()
    ];
    inside = {
        p: three(),
        n: 1
    };
    named = new Map([
        [
            "a",
            three()
        ]
    ]);
    holder = new Holder(three());
    failed = fails();
    caught = fails().catch((e)=>String(e));
    both = Promise.all([
        three(),
        three()
    ]);
    unread = three();
    there = maybe(early);
    none = maybe(!early);
    source = new Three();
    sources = [
        {
            next: async ()=>"s"
        },
        new Three()
    ];
    constructor(own){
        this.own = own;
    }
}
class More extends Forms {
    more = three();
}
async function main() {
    const q = new Queue();
    const order = [];
    const jobs = [
        1,
        2,
        3
    ].map((n)=>q.run(async ()=>{
            order.push(n);
            return n * 2;
        }));
    console.log((await Promise.all(jobs)).join(), order.join(), q.ran);
    for (const f of [
        new Forms("a"),
        new More("b")
    ]){
        console.log(await f.value, await f.value, await f.loose, await f.maybe, await f.cast);
        console.log(await f.chosen, (await Promise.all(f.all)).length, await f.inside.p);
        console.log(await f.named.get("a"), await f.holder.held, f.own);
        try {
            await f.failed;
        } catch (e) {
            console.log(String(e));
        }
        console.log(await f.caught, await f.both);
        console.log(await f.there, f.none, await f.source.next(), await f.sources[0].next());
    }
    const m = new More("c");
    m.failed.catch(()=>{});
    const again = {
        ...m.inside
    };
    console.log(await m.more, again.p === m.inside.p, await again.p);
}
main();
