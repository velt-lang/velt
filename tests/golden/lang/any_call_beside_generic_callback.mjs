class SetupError extends Error {
}
class Topic {
    subs = [];
    subscribe(handler) {
        this.subs.push(handler);
    }
    publish(data) {
        for (const s of this.subs){
            s(data);
        }
    }
}
function outside(name) {
    throw new SetupError(name + " outside of setup");
}
let current = null;
function onMounted(fn) {
    if (current) {
        current.onMounted(fn);
    } else {
        outside("onMounted");
    }
}
function onCreated(fn) {
    if (current) {
        current.onCreated(fn);
    } else {
        outside("onCreated");
    }
}
function mount(setup) {
    const mounted = [];
    const created = [];
    const ctx = {
        name: "ctx",
        onMounted: (fn)=>{
            mounted.push(fn);
        },
        onCreated: (fn)=>{
            created.push(fn);
        }
    };
    current = ctx;
    const render = setup(ctx);
    current = null;
    for (const f of created){
        f();
    }
    for (const f of mounted){
        f({
            el: "div"
        });
    }
    return render();
}
const Portal = ({ onMounted, onCreated })=>{
    onMounted(({ el })=>{
        console.log("mounted", el);
    });
    onCreated(()=>{
        console.log("created");
    });
    return ()=>"portal";
};
const Hooks = (ctx)=>{
    onMounted((c)=>{
        console.log("hook", c.el, ctx.name);
    });
    onCreated(()=>{
        console.log("hook created");
    });
    return ()=>"hooks";
};
function patch(o, key, value) {
    o[key] = value;
}
const style = {
    color: ""
};
patch(style, "color", "red");
console.log(mount(Portal), style.color, mount(Hooks));
function attempt(f) {
    try {
        f();
    } catch (e) {
        console.log("caught", e instanceof SetupError, e.message);
    }
}
const topic = new Topic();
topic.subscribe((s)=>{
    if (s === "bad") {
        outside(s);
    }
    console.log("got", s);
});
const held = {
    topic,
    Portal,
    onMounted,
    onCreated,
    outside
};
held.topic.publish("a");
try {
    held.topic.publish("bad");
} catch (e) {
    console.log("caught", e instanceof SetupError, e.message);
}
attempt(()=>held.topic.publish("bad"));
attempt(()=>held.onMounted(()=>{}));
attempt(()=>held.onCreated(()=>{}));
attempt(()=>held.outside("held"));
const loud = {
    run: (fn)=>{
        fn();
    }
};
const quiet = {
    run: (fn)=>{
        fn();
    }
};
patch(loud, "run", (fn)=>{
    fn();
    outside("loud");
});
attempt(()=>loud.run(()=>{
        console.log("in loud");
    }));
quiet.run(()=>{
    console.log("in quiet");
});
const anyQuiet = quiet;
anyQuiet.run(()=>{
    console.log("quiet through any");
});
