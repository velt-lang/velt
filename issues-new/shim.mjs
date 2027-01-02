globalThis.sleep=(ms)=>new Promise(r=>setTimeout(r,ms));
globalThis.spawn=(f)=>Promise.resolve().then(f);
globalThis.Mutex=class{constructor(v){this.v=v} with(f){return f(this.v)}};
globalThis.RwLock=class{constructor(v){this.v=v} read(f){return f(this.v)} write(f){return f(this.v)}};
globalThis.shared=(x)=>x;
