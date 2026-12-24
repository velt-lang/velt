function provide(load) {
    const s = {
        state: "pending",
        data: null
    };
    const loaded = load().then((v)=>{
        s.state = "ready";
        s.data = v;
    });
    return {
        get state () {
            return s.state;
        },
        get value () {
            return s.data;
        },
        match (arms) {
            return s.state === "ready" ? arms.ready(s.data) : arms.pending();
        },
        refresh: ()=>loaded
    };
}
function use(load) {
    const instance = {
        provide
    };
    return instance.provide(load);
}
async function main() {
    const u = use(async ()=>"hi");
    const say = ()=>u.match({
            pending: ()=>"...",
            ready: (v)=>v + "!"
        });
    console.log(u.state, u.value, say());
    await u.refresh();
    console.log(u.state, u.value, say());
    const s = {
        state: "off",
        data: null
    };
    const held = {
        get state () {
            return s.state;
        },
        get value () {
            return s.data;
        },
        go: ()=>s.state
    };
    const w = held;
    console.log(w.state, w.value, w.go());
    s.state = "on";
    s.data = "light";
    console.log(w.state, w.value, w.go());
    if (w.state === "on") {
        console.log(w.value.length);
    }
    switch(w.state){
        case "off":
            console.log("it is off");
            break;
        case "on":
            console.log("it is on:", w.value);
    }
}
main();
