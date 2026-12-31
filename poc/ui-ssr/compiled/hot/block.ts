// In development a template with the same content is the same one, also when its module is loaded again.
export * from "../../b/ui/browser/core/block";
import * as core from "../../b/ui/browser/core/block";
const known = new Map<string, any>();
export function template(spec: any, kinds: any): any {
  const key = JSON.stringify([spec, kinds]);
  let t = known.get(key);
  if (t === undefined) known.set(key, (t = core.template(spec, kinds)));
  return t;
}
