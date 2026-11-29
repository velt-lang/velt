// Node twin of object_freeze_mark_unused.velt (#3513): prints object_freeze_mark_unused.out.
function setPort(c, port) {
    try {
        c.port = port;
    }
    catch (e) {
        console.log("frozen", e.message);
    }
}
const once = { port: 80 };
Object.freeze(once);
const other = { port: 81 };
setPort(other, 82);
const rows = [1, 2];
Object.freeze(rows);
function size(xs) {
    return xs.length;
}
console.log(other.port, size([3, 4, 5]));
export {};
