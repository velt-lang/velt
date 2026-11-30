class Plain {
    x = 0;
    get v() {
        return this.x;
    }
    set v(n) {
        this.x = n ?? 0;
    }
    read() {
        return this.x;
    }
}
class Checked {
    x = 0;
    get v() {
        if (this.x < 0)
            throw new Error("negative " + this.x);
        return this.x;
    }
    set v(n) {
        if ((n ?? 0) > 99)
            throw new RangeError("too big " + n);
        this.x = n ?? 0;
    }
    read() {
        return this.x;
    }
}
function put(c, n) {
    c.v = n;
}
function putAll(cs, n) {
    let ok = 0;
    for (const c of cs) {
        try {
            c.v = n;
            ok++;
        }
        catch (e) {
            console.log("generic caught", e.message);
        }
    }
    return ok;
}
function main() {
    let seen = 0;
    const strict = {
        set v(n) {
            if ((n ?? 0) > 9)
                throw new RangeError("literal too big " + n);
            seen = n ?? 0;
        },
        read() {
            return seen;
        },
    };
    const checked = new Checked();
    const cells = [new Plain(), strict, checked];
    for (const c of cells) {
        try {
            put(c, 120);
            console.log("put", c.read());
        }
        catch (e) {
            console.log("put caught", e instanceof RangeError, e.message);
        }
    }
    console.log("ok", putAll(cells, 20));
    checked.x = -5;
    const asCell = checked;
    try {
        console.log("read", asCell.v);
    }
    catch (e) {
        console.log("read caught", e.message);
    }
    let calls = 0;
    const g = {
        get level() {
            calls++;
            if (calls > 1)
                throw new Error("level read " + calls);
            return 3;
        },
        set level(n) {
            if (n < 0)
                throw new Error("level " + n);
        },
        name() {
            return "g";
        },
    };
    console.log(g.level);
    try {
        console.log(g.level);
    }
    catch (e) {
        console.log("level caught", e.message);
    }
    try {
        g.level = -1;
    }
    catch (e) {
        console.log("level write caught", e.message);
    }
    console.log("end", seen, g.name());
}
main();
