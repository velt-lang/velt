"""K copies of a typed-proxy fallback program, each throwing its own error class: the scaling
row of bench/proxy/typed_field_check_rows.sh (many distinct trap error types reaching one site).
usage: gen_trap_classes.py K out.velt"""
import sys

k, out = int(sys.argv[1]), sys.argv[2]
parts = ['let failing = "nope";']
for i in range(k):
    parts.append(f"""
class SigxError{i} extends Error {{}}
class Item{i} {{
  name: string;
  rank: number;
  constructor(name: string, rank: number) {{
    this.name = name;
    this.rank = rank;
  }}
}}
function proxied{i}(name: string, rank: number): Item{i} {{
  return new Proxy(new Item{i}(name, rank), {{
    get(t: any, k: any, r: any): any {{
      if (k === failing) {{
        throw new SigxError{i}("read " + String(k));
      }}
      return Reflect.get(t, k, r);
    }},
  }}) as Item{i};
}}
const items{i}: Item{i}[] = [proxied{i}("c", 3), proxied{i}("a", 1), proxied{i}("b", 2)];
function byRank{i}(x: Item{i}, y: Item{i}): number {{
  return x.rank - y.rank;
}}
function read{i}(): string {{
  return items{i}[0].name;
}}
function run{i}(): void {{
  items{i}.sort(byRank{i});
  failing = "name";
  try {{
    console.log(read{i}());
  }} catch (e) {{
    console.log("caught", e instanceof SigxError{i});
  }}
  failing = "nope";
}}
run{i}();""")
with open(out, "w", encoding="utf-8") as f:
    f.write("\n".join(parts) + "\n")
