// Node twin of caught_as_any_members.velt.
function thrower(x) {
    throw x;
}
class Reply extends Error {
    data;
    constructor(data){
        super("reply");
        this.data = data;
    }
}
function inTypeScript() {
    try {
        throw {
            cause: 2,
            stack: 8
        };
    } catch (e) {
        console.log(e.cause, e.stack, e.cause);
    }
    try {
        throw new Error("y", {
            cause: {
                name: "m"
            }
        });
    } catch (e) {
        console.log(e.cause.name, e.cause?.name);
        const kept = e.cause;
        console.log(kept.name);
    }
    try {
        throw new Reply({
            x: 2
        });
    } catch (e) {
        console.log(e.data.x, e instanceof Reply ? e.data.x : 0);
    }
}
class Api extends Error {
    data;
    constructor(data){
        super("api");
        this.data = data;
    }
}
function main() {
    try {
        thrower({
            cause: 1,
            name: "N",
            stack: 7
        });
    } catch (e) {
        console.log(e.cause, e.name, e.stack, e.message);
    }
    try {
        thrower("a");
    } catch (e) {
        console.log(e.name, e.message, e.length);
    }
    try {
        throw new Error("x", {
            cause: {
                name: "n"
            }
        });
    } catch (e) {
        console.log(e.cause.name, e.cause?.name, e.message);
        const kept = e.cause;
        console.log(kept.name, e.nothing?.name);
    }
    try {
        throw new Api({
            x: 1
        });
    } catch (e) {
        console.log(e.data.x);
        if (e instanceof Api) {
            console.log(e.data.x, e.cause, e.message);
        }
    }
    inTypeScript();
}
main();
