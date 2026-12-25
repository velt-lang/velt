const env = { port: "1" };
const opts = { ...env };
opts.host = "h";
console.log({ ...opts, host: "z" }, opts, env);
const read = JSON.parse('{"port":"2"}');
read.host = "a host on the heap, long enough";
const { host, ...rest } = read;
console.log(host, rest, Object.assign({}, read));
const pairs = [
    ["host", "a"],
    ["port", "1"],
];
const config = Object.fromEntries(pairs);
config.port = "2";
config.tls ??= "no";
const other = { host: "x", port: "y" };
console.log({ ...other }, config.port, { ...config });
const counted = Object.fromEntries([["port", "5"]]);
counted.n = Number(counted.port);
console.log(counted, { ...counted });
function make() {
    const r = {};
    r["p"] = 2;
    const o = r;
    o.s = "x";
    return o;
}
function row(i) {
    const r = {};
    r["port"] = "row " + i;
    return r;
}
const again = (i) => row(i);
console.log(make(), { ...make() });
for (let i = 0; i < 2; i++) {
    const o = again(i);
    o.host = "h" + i;
    console.log({ ...o });
}
export {};
