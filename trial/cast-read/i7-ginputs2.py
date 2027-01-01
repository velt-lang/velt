from pathlib import Path
for k,v in {"gkswap":"function swap(s:string):string {\n const m = /(a)()/.exec(s)!;\n let [a,b] = [m[0],m[1]];\n [a,b]=[b,a];\n return a+b;\n}\nconsole.log(swap(\"a\"));","gfield":"let row = { v: \"\" };\nconst clear = /()(x)?/.exec(\"\")!;\nfor (let i=1;i<=2;++i) {\n const [s = \"fallback\"] = [clear[i]];\n row.v=s;\n console.log(typeof row.v, row.v.length, row.v);\n}\nconst [missing] = [clear[2]];\nconst a: string = missing;\nconsole.log(typeof a);"}.items():
    Path(k+'.velt').write_text(v+'\n')
    Path(k+'.mts').write_text(v+'\n')
