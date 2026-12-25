class Scene {
    name;
    drawn = [];
    constructor(name){
        this.name = name;
    }
    text(s, x) {
        this.drawn.push(`${s}@${x}`);
        churn();
        return `${this.name}:${this.drawn.length}`;
    }
    watch(p) {
        const x = p.x;
        churn();
        this.drawn.push(`${x}`);
        return `${this.name}:${this.drawn.join(",")}`;
    }
    move(p) {
        p.x = 5;
        churn();
        this.drawn.push("moved");
        return `${this.name}:${this.drawn.join(",")}`;
    }
    through(p) {
        const x = p.x;
        churn();
        return `${this.name}:${x}`;
    }
}
class Point {
    x;
    constructor(x){
        this.x = x;
    }
}
class Stage {
    scene;
    constructor(scene){
        this.scene = scene;
    }
}
class Fixed {
    scene;
    constructor(scene){
        this.scene = scene;
    }
}
const kept = [];
function churn() {
    for(let i = 0; i < 20; i++){
        const s = new Scene(`other${i}`);
        s.drawn.push("other");
        kept.push(s);
    }
    kept.length = 0;
}
const stage = new Stage(new Scene("s0"));
const fixed = new Fixed(new Scene("fixed"));
let count = 0;
function replace() {
    count++;
    stage.scene = new Scene(`s${count}`);
}
const point = new Proxy(new Point(1), {
    get (t, k) {
        if (k === "x") {
            replace();
        }
        return Reflect.get(t, k);
    },
    set (t, k, v) {
        replace();
        return Reflect.set(t, k, v);
    }
});
function watched(s, p) {
    return s.scene.watch(p);
}
console.log(watched(stage, point), stage.scene.name);
function moves(s, p) {
    return s.scene.move(p);
}
console.log(moves(stage, point), stage.scene.name);
function generic(s, p) {
    return s.scene.through(p);
}
console.log(generic(stage, point), stage.scene.name);
function argument(s, p) {
    return s.scene.text("a", p.x);
}
console.log(argument(stage, point), stage.scene.name);
function steady(f, p) {
    let last = "";
    for(let i = 0; i < 3; i++){
        last = f.scene.text(`${i}`, p.x);
    }
    return last;
}
console.log(steady(fixed, point), fixed.scene.drawn, count);
let given = 0;
const seen = new Proxy(new Stage(new Scene("target")), {
    get (t, k) {
        if (k === "scene") {
            given++;
            return new Scene(`given${given}`);
        }
        return Reflect.get(t, k);
    }
});
function trapped(s) {
    return s.scene.text("c", 1) + s.scene.text("d", 2);
}
console.log(trapped(seen), given, trapped(stage), given);
class Named {
    scene = new Scene("named");
}
const named = new Named();
function byName(target, key) {
    Reflect.set(target, key, new Scene("by name"));
}
function calls(n, f) {
    return n.scene.text(run(f), 1) + n.scene.name;
}
function run(f) {
    f();
    churn();
    return "e";
}
console.log(calls(named, ()=>byName(named, "scene")));
class First {
    scene = new Scene("first");
}
class Second {
    scene = new Scene("second");
}
function byNameOf(target, key) {
    const any = target;
    Reflect.set(any, key, new Scene("generic"));
}
function callsFirst(n, f) {
    return n.scene.text(run(f), 1) + n.scene.name;
}
function callsSecond(n, f) {
    return n.scene.text(run(f), 1) + n.scene.name;
}
const first = new First();
const second = new Second();
console.log(callsFirst(first, ()=>byNameOf(first, "scene")));
console.log(callsSecond(second, ()=>byNameOf(second, "scene")));
class Inside {
    scene = new Scene("inside");
}
class Around {
    inside = new Inside();
}
function reach(x) {
    Reflect.set(x.inside, "scene", new Scene("reached"));
}
function callsInside(n, f) {
    return n.scene.text(run(f), 1) + n.scene.name;
}
const around = new Around();
console.log(callsInside(around.inside, ()=>reach(around)));
