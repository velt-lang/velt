export function installOnWorkers(h) { return { spawnOn: (i, f) => f(h), async release() {} }; }
