import { BASE, EXACT, LIMIT, MODE, NAMES } from "./_param_default_const/lib.mjs";
const LOCAL = "local";
const FLAG = true;
function starts(path, base = BASE) {
    return path.startsWith(base);
}
function more(n = LIMIT, flag = FLAG, name = LOCAL) {
    return `${n + 1} ${!flag} ${name.toUpperCase()}`;
}
function kept(a = EXACT, m = MODE) {
    return m === "off" ? a : m;
}
function count(names = NAMES, all = [
    BASE
]) {
    return names.length + all.length;
}
class Server {
    base;
    constructor(base = BASE){
        this.base = base;
    }
    at(path, base = BASE) {
        return this.base + base + path;
    }
}
const arrow = (base = BASE, n = LIMIT)=>base.length + n;
console.log(starts("/fn/x"), starts("/other/x"), starts("/other/x", "/other"));
console.log(more(), more(7, false, "z"));
console.log(kept(), kept("x", "on"));
console.log(count(), count([
    "q"
], [
    "r",
    "s",
    "t"
]));
console.log(new Server().at("/p"), new Server("/s").at("/p", "/q"));
console.log(arrow(), arrow("/", 1));
