class Base {
    name;
    ctx;
    log = [];
    constructor(name, ctx){
        this.name = name;
        this.ctx = ctx;
    }
    use(p, o) {
        p.install(this, o);
        return this;
    }
    provide(key, value) {
        this.log.push(key);
        return value;
    }
}
const first = {
    install (app, o) {
        app.log.push("first" + o?.a);
        console.log(app.provide("x", 5) + 1, app.provide("y", "s").length);
    }
};
const second = {
    install (app, o) {
        app.use(first, {
            a: 7
        });
        app.log.push(o ?? "none");
    }
};
const app = new Base("n", new Date(5));
console.log(app.use(first, {
    a: 1
}).use(second, "opt").use(second).ctx.getTime());
console.log(app.log.join());
const apps = [
    app,
    new Base("m", "c")
];
for (const a of apps){
    console.log(a.use(second, "l").name, a.log.length, a.provide("q", a.ctx) === a.ctx);
}
function box(value) {
    return {
        value,
        map (f) {
            return box(f(value));
        },
        or (u) {
            return value ?? u;
        },
        run (f) {
            return f(value);
        }
    };
}
const b = box(3);
console.log(b.map((x)=>x + 1).map((x)=>"s" + x).value, b.or("z"));
try {
    b.run((x)=>{
        throw new RangeError("r" + x);
    });
} catch (e) {
    console.log(e.name, e.message);
}
class Routes {
    list = [];
    get(path, h) {
        this.list.push({
            path,
            h: (c)=>h(path, c)
        });
        return this;
    }
    run(path, c) {
        for (const r of this.list){
            if (r.path === path) {
                return r.h(c);
            }
        }
        return "404";
    }
    mount(prefix, r, f) {
        this.list.push({
            path: prefix,
            h: (c)=>r.run("/", f(c))
        });
        return this;
    }
}
function logged(r) {
    return r.get("/log", (p, c)=>p + ":" + c.user);
}
const routes = new Routes();
logged(routes).get("/x", (p, c)=>c.user.length + p);
const sub = new Routes();
sub.get("/", (_, c)=>"n" + c * 2);
const outer = routes;
outer.mount("/m", sub, (c)=>c.user.length);
console.log(routes.run("/log", {
    user: "bo"
}), routes.run("/x", {
    user: "bo"
}));
console.log(routes.run("/m", {
    user: "bob"
}), outer.run("/q", {
    user: ""
}));
