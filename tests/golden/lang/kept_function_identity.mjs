// The program of kept_function_identity.velt, without its types.
const listeners = new Set();
const hook = {
    on (listener) {
        listeners.add(listener);
        return ()=>{
            listeners.delete(listener);
        };
    },
    size: ()=>listeners.size
};
const off = hook.on((e)=>console.log("got", e));
let seen = 0;
const off2 = hook.on((e)=>{
    seen += e.length;
});
console.log(hook.size());
listeners.forEach((l)=>l("ab"));
off();
off();
console.log(hook.size(), seen);
off2();
console.log(hook.size());
class Emitter {
    handlers = [];
    on;
    once;
    constructor(){
        this.on = (h)=>{
            this.handlers.push(h);
            return ()=>{
                this.handlers = this.handlers.filter((x)=>x !== h);
            };
        };
        this.once = (h)=>{
            const stop = this.on((s)=>{
                stop();
                h(s);
            });
        };
    }
    emit(s) {
        for (const h of [
            ...this.handlers
        ]){
            h(s);
        }
    }
}
const e = new Emitter();
const stop = e.on((s)=>console.log("on", s));
e.once((s)=>console.log("once", s));
e.emit("1");
e.emit("2");
stop();
e.emit("3");
console.log(e.handlers.length);
const kept = [];
const twice = (h)=>{
    kept.push(h);
    kept.push(h);
    return kept[kept.length - 1] === kept[kept.length - 2];
};
console.log(twice((s)=>console.log(s)), twice((s)=>{
    seen++;
}), kept[0] === kept[2], kept.indexOf(kept[3]));
const table = new Map();
const count = (h)=>{
    table.set(h, (table.get(h) ?? 0) + 1);
    return ()=>table.get(h);
};
console.log(count((s)=>{
    seen += 2;
})());
for(let i = 0; i < 3; i++){
    const drop = hook.on(()=>{
        seen += i;
    });
    drop();
}
console.log(hook.size());
let n = 0;
const run = (f)=>{
    f();
    return f;
};
for(let i = 0; i < 1000; i++){
    run(()=>{
        n += i;
    });
}
console.log(n);
