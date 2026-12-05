// The Node twin of tests/golden/lang/ctor_init_try.velt; its .out is what Node 22 prints.
function boom(fail) {
    if (fail) {
        throw new Error("boom");
    }
}
class Box {
    v;
    constructor(v) {
        this.v = v;
    }
}
class Both {
    box;
    constructor(fail) {
        try {
            boom(fail);
            this.box = new Box(1);
        }
        catch {
            this.box = new Box(2);
        }
        console.log("both", this.box.v);
    }
}
class Rethrow {
    box;
    constructor(fail) {
        try {
            boom(fail);
            this.box = new Box(3);
        }
        catch (e) {
            console.log("rethrow caught");
            throw e;
        }
        console.log("rethrow", this.box.v);
    }
}
class Before {
    box;
    constructor() {
        this.box = new Box(4);
        try {
            boom(true);
        }
        catch {
            console.log("before", this.box.v);
        }
    }
}
class InTry {
    box;
    constructor() {
        try {
            this.box = new Box(5);
            console.log("in try", this.box.v);
        }
        catch {
            this.box = new Box(0);
        }
    }
}
class Finally {
    box;
    name;
    constructor(fail) {
        this.name = "f";
        try {
            boom(fail);
        }
        catch {
            console.log("finally caught");
        }
        finally {
            this.box = new Box(6);
        }
        console.log("finally", this.name, this.box.v);
    }
}
class Early {
    box;
    constructor(fail) {
        this.box = new Box(7);
        if (fail) {
            return;
        }
        this.box = new Box(8);
    }
}
class Nested {
    box;
    constructor(fail) {
        try {
            try {
                boom(fail);
                this.box = new Box(9);
            }
            catch (e) {
                throw e;
            }
            console.log("nested", this.box.v);
        }
        catch {
            this.box = new Box(10);
        }
    }
}
new Both(false);
new Both(true);
new Rethrow(false);
try {
    new Rethrow(true);
}
catch (e) {
    console.log("rethrow outside", e.message);
}
new Before();
new InTry();
new Finally(false);
new Finally(true);
console.log("early", new Early(true).box.v, new Early(false).box.v);
console.log("nested outside", new Nested(true).box.v, new Nested(false).box.v);
