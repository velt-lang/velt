// Node twin of proxy_typed_field_chain.velt.
// A typed proxy read through a chain of fields (#5264): `L0` may hold a proxy (an `any` is
// converted to it), so each field read on it converts the `get` trap's answer to the field's
// class, which may then hold a proxy too. The closure of those classes is one step, not one
// lowering pass per class of the chain (twenty here, more than the passes allowed). The fields
// are read-only, so no write through `any` converts to their classes either.
class L19 { v = 19; }
class L18 { v = 18; next = new L19(); }
class L17 { v = 17; next = new L18(); }
class L16 { v = 16; next = new L17(); }
class L15 { v = 15; next = new L16(); }
class L14 { v = 14; next = new L15(); }
class L13 { v = 13; next = new L14(); }
class L12 { v = 12; next = new L13(); }
class L11 { v = 11; next = new L12(); }
class L10 { v = 10; next = new L11(); }
class L9 { v = 9; next = new L10(); }
class L8 { v = 8; next = new L9(); }
class L7 { v = 7; next = new L8(); }
class L6 { v = 6; next = new L7(); }
class L5 { v = 5; next = new L6(); }
class L4 { v = 4; next = new L5(); }
class L3 { v = 3; next = new L4(); }
class L2 { v = 2; next = new L3(); }
class L1 { v = 1; next = new L2(); }
class L0 { v = 0; next = new L1(); }

let gets = 0;
function proxied(o) {
  return new Proxy(o, {
    get(t, k, r) {
      gets++;
      const v = Reflect.get(t, k, r);
      // Every object read through the proxy comes back proxied too.
      return typeof v === "object" ? proxied(v) : v;
    },
  });
}

const p = proxied(new L0());
console.log(p.v, p.next.v, p.next.next.next.next.next.v);
const end = p.next.next.next.next.next.next.next.next.next.next.next.next.next.next.next.next.next.next.next;
console.log(end.v, gets);
