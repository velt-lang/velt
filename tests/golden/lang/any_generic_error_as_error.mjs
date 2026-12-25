class B {
    k = 1;
}
class G extends B {
    v;
    constructor(v){
        super(), this.v = v;
    }
}
function wrap(v) {
    return new G(v);
}
function read(b) {
    return b.v;
}
console.log(read(wrap(1)), read(wrap("a")), read(wrap({
    q: 1
})), read(new B()));
class Err extends Error {
    info;
    constructor(m, info){
        super(m), this.info = info;
    }
}
function boom(i) {
    if (i === 0) {
        throw new Err("n", 3);
    }
    if (i === 1) {
        throw new Err("o", {
            code: "E"
        });
    }
}
for(let i = 0; i < 2; i++){
    try {
        boom(i);
    } catch (e) {
        const x = e;
        console.log(x.message, x.info, x.info.code);
    }
}
const w = wrap(4);
const p = w;
p.v = 6;
console.log(read(w), p.v, w === p);
