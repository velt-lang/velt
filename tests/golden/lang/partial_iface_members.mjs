class K {
    async later() {
        return 5;
    }
    o(...a) {
        return a.length;
    }
    pre(s, ...a) {
        return s + a.join();
    }
}
const l = {
    async later () {
        return 6;
    },
    o (...a) {
        return a.length * 10;
    },
    pre: (s, ...a)=>s
};
async function use(p) {
    console.log(await p.later?.(), p.o?.(1, 2, 3), p.pre?.("a", "b", "c"));
}
await use(new K());
await use(l);
await use({
    later: async ()=>1
});
await use({});
class Bad {
    async later() {
        throw new Error("no");
    }
    o() {
        return 0;
    }
    pre(s) {
        return s;
    }
}
try {
    await use(new Bad());
} catch (e) {
    console.log(e.message);
}
let store = "u";
function makeAcc() {
    return {
        get url () {
            return store;
        },
        set url (v){
            store = v;
        },
        get n () {
            return 3;
        },
        go () {
            console.log("go", this.url);
        }
    };
}
class AccessorClass {
    #u = "a";
    get url() {
        return this.#u;
    }
    set url(v1) {
        this.#u = v1;
    }
    get n() {
        return 1;
    }
    go() {
        console.log("class", this.url);
    }
}
function accessors(p) {
    console.log(p.url, p.n);
    p.url = "w";
    p.go?.();
    console.log(p.url);
}
accessors(makeAcc());
accessors(new AccessorClass());
accessors({
    url: "o"
});
console.log(store);
class Req {
    url;
    constructor(url){
        this.url = url;
    }
}
function toScope(init) {
    const incoming = init instanceof Req ? {
        request: init
    } : init;
    return incoming.locals ? incoming : {
        ...incoming,
        locals: {}
    };
}
class FullScope {
    request = new Req("f");
    locals = {
        a: 1
    };
    status(c) {
        console.log("st", c);
    }
}
const full = new FullScope();
console.log(toScope(full) === full, toScope(new Req("x")), toScope({
    request: new Req("y")
}));
const lit = {
    request: new Req("l"),
    locals: {},
    status (c) {
        console.log("lit", c);
    }
};
const c = toScope(lit);
c.status?.(3);
console.log(c === lit);
const copy = {
    ...c,
    locals: {
        z: 1
    }
};
copy.status?.(4);
console.log(copy === c, Object.keys(copy).join());
