type Cfg = { port?: number; host?: string }
function conf(a: any): Cfg { const c = a as Cfg; c.port ??= 80; return c }
class Opt { host = "h"; port: number | undefined = undefined }
const o = new Opt(); const e: any = {}; const e2: any = { zz: 1 };
console.log(conf(o).port, o.port, conf(e).port, e.port, conf(e2).port, JSON.stringify(e2))
