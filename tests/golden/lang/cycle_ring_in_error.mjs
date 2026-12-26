class Kid {
    boss;
    constructor(b){
        this.boss = b;
    }
}
class Boss {
    kids = [];
    held = new Map();
    pair = null;
    name() {
        return "boss" + this.kids.length;
    }
}
class Vice extends Boss {
    deputy = null;
    name() {
        return "vice/" + super.name();
    }
}
class Top {
    h = null;
    it = null;
}
class Tn extends Top {
    name() {
        return "tn";
    }
}
class MyErr extends Error {
    from = null;
    ctx = null;
}
function round(i) {
    const b = i % 2 === 0 ? new Boss() : new Vice();
    b.kids.push(new Kid(b));
    b.held.set("me", b);
    b.pair = [
        b,
        i
    ];
    if (b instanceof Vice) b.deputy = b;
    const t = new Tn();
    t.it = t;
    t.h = {
        b: t
    };
    try {
        const e = new MyErr("bad" + i);
        e.from = e;
        e.ctx = b;
        throw e;
    } catch (e) {
        if (e instanceof MyErr) return e.message + e.ctx.name() + t.h.b.name();
    }
    return "";
}
function main() {
    let n = 0;
    for(let i = 0; i < 9000; i++)n += round(i).length;
    console.log(n, round(1), round(2));
}
main();
