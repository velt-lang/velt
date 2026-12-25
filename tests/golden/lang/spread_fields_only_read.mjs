const defaults = {
    host: "local",
    port: 1,
    verbose: true
};
const shown = {
    host: "z",
    port: 9
};
console.log(shown, JSON.stringify([
    shown
]));
const url = (o)=>`${o.host}:${o.port}`;
function passed(o) {
    const same = o;
    return url(same);
}
console.log(url({
    ...defaults,
    port: 2
}), passed({
    ...defaults,
    port: 3
}));
function parts({ host, port }) {
    return host + port;
}
async function later(o) {
    await Promise.resolve();
    return o.port;
}
console.log(parts({
    ...defaults
}), await later({
    ...defaults,
    port: 4
}));
function maybe(o) {
    if (!o) return "none";
    return o.host + (o?.port ?? 0);
}
function given(o = shown) {
    const { host } = o;
    return host;
}
console.log(maybe({
    ...defaults,
    port: 5
}), maybe(), given({
    ...defaults
}), given());
class Client {
    port;
    constructor(o){
        this.port = o.port;
    }
    moved(o) {
        o.port += this.port;
        return o.port;
    }
}
const client = new Client({
    ...defaults,
    port: 6
});
console.log(client.port, client.moved({
    ...defaults,
    port: 7
}));
function kept(o) {
    return ()=>o.host + o.port;
}
console.log(kept({
    ...defaults,
    port: 8
})());
class Port {
    static of(o) {
        return o?.port ?? 0;
    }
}
function big(o) {
    if (o && o.port > 8) {
        return true;
    }
    return false;
}
console.log(Port.of({
    ...defaults,
    port: 9
}), Port.of(), big({
    ...defaults,
    port: 10
}));
function made(port) {
    return {
        ...defaults,
        port
    };
}
const local = ()=>({
        ...defaults
    });
async function soon() {
    await Promise.resolve();
    return {
        ...defaults,
        port: 12
    };
}
const m = made(11);
m.port++;
const { host } = local();
console.log(m.port, made(3).port, host, local().port, (await soon()).port);
