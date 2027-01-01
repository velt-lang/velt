from pathlib import Path
import sys
import re
for count in (1,4,16):
    for typ in ("any","Error"):
        out=Path(f"{typ}-{count}")
        out.mkdir(exist_ok=True)
        if sys.argv[1]=="make":
            decls=[f'class Issue{k} extends Error {{ code: number = {k}; }}' for k in range(count)]
            lines=[f'function write(value: {typ}) {{ console.log(JSON.stringify(value)); }}']
            lines += [f'write(new Issue{k}("failure"));' for k in range(count)]
            (out/"main.velt").write_text("\n".join(decls+lines)+"\n")
            (out/"want").write_text("".join('{"code":'+str(k)+'}\n' for k in range(count)))
        else:
            gen=list((out/"gen").rglob("*.velt"))
            lines=[line for f in gen for line in f.read_text().splitlines() if "function " in line]
            writers=[s for s in lines if "writeJson" in s]
            print(out,len(gen),"generated files",len(lines),"generated fns",len(writers),"named writeJson",sum("Issue" in x for x in lines),"typed Issue", flush=True)
            print(*(line[:160] for line in lines[:2]),sep="\n")
            for mode in ("debug","release"):
                vir=(out/(mode+".vir")).read_text().splitlines()
                fns=[s for s in vir if s.startswith("fn#")]
                ws=[s for s in fns if "writeJson" in s]
                print(mode,len(fns),"fns",len(ws),"writeJson",sum("Issue" in s for s in ws),"Issue writers",sum(re.search(r"_Gany(keys|reflect).*Issue",s)!=None for s in fns),"anykeys+reflect")
                print(*(x[:172] for x in ws[:3]),sep="\n")
