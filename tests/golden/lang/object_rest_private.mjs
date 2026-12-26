// Node twin of object_rest_private.velt.
class Acct {
    id;
    secret;
    level;
    #hidden = 7;
    name = "decl";
    constructor(id){
        this.id = id;
        this.secret = "s";
        this.level = 2;
    }
    hidden() {
        return this.#hidden;
    }
}
class Self {
    a = 1;
    b = 2;
    copy() {
        const { a, ...r } = this;
        console.log(a, r, JSON.stringify(r));
    }
    taken() {
        const { b, ...r } = this;
        console.log(b, r);
    }
}
class P {
    p = 1;
    q = 2;
}
class Q extends P {
    r = 3;
}
class Open {
    #hidden = 1;
    shown = 2;
    peek() {
        return this.#hidden;
    }
}
function main() {
    const { id, ...ar } = new Acct(1);
    console.log(id, ar, JSON.stringify(ar), Object.keys(ar));
    new Self().copy();
    new Self().taken();
    const { r, ...qr } = new Q();
    console.log(r, qr);
    const { ...open } = new Open();
    console.log(open);
}
main();
