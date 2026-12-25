class Scene {
    name;
    drawn = [];
    constructor(name){
        this.name = name;
    }
    after(f, s) {
        f();
        for(let i = 0; i < 20; i++){
            kept.push(new Scene(`other${i}`));
        }
        kept.length = 0;
        this.drawn.push(s);
        return `${this.name}:${this.drawn.join(",")}`;
    }
}
class View {
    scene;
    constructor(scene){
        this.scene = scene;
    }
}
const kept = [];
const view = new View(new Scene("first"));
function run(v, same) {
    return v.scene.after(()=>{
        Object.assign(same, {
            scene: new Scene("second")
        });
    }, "x");
}
const sameView = view;
console.log(run(view, sameView), view.scene.name);
