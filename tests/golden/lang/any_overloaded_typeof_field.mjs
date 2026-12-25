function signal(target) {
    return typeof target === "object" ? target : {
        value: target
    };
}
const ctx = {
    signal: signal
};
const s = ctx.signal(3);
console.log(s.value);
