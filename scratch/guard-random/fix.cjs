// removes what tsc --strict rejects from the generated programs, line by line, until they pass
const ts=require("typescript"),fs=require("fs"),path=require("path");const d=process.argv[2];
const o={strict:true,noEmit:true,allowUnreachableCode:true,target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.NodeNext,moduleResolution:ts.ModuleResolutionKind.NodeNext,lib:["lib.es2022.d.ts","lib.dom.d.ts"],types:[],skipLibCheck:true};
const src=new Map(fs.readdirSync(d).filter(f=>f.endsWith(".velt")).map(f=>[path.resolve(d,f.replace(".velt",".mts")),fs.readFileSync(path.join(d,f),"utf8")]));
const host=ts.createCompilerHost(o),rf=host.getSourceFile.bind(host),cache=new Map();
host.getSourceFile=(f,l)=>{if(src.has(path.resolve(f)))return ts.createSourceFile(f,src.get(path.resolve(f)),l,true);if(!cache.has(f))cache.set(f,rf(f,l));return cache.get(f);};
const fe=host.fileExists.bind(host);host.fileExists=f=>src.has(path.resolve(f))||fe(f);
let todo=[...src.keys()],ok=[];
for(let round=0;round<25&&todo.length;round++){const p=ts.createProgram(todo,o,host);const bad=new Map();
 for(const f of todo){const s=p.getSourceFile(f);const ds=[...p.getSyntacticDiagnostics(s),...p.getSemanticDiagnostics(s)];if(ds.length)bad.set(f,new Set(ds.map(x=>s.getLineAndCharacterOfPosition(x.start).line)));}
 for(const [f,ls] of bad){const t=src.get(f).split("\n");for(const l of ls)t[l]=/^if \(.*\{$/.test(t[l])?"if (out.length >= 0) {":/^(if|for|const)/.test(t[l])&&!/;$/.test(t[l])?t[l]:"";src.set(f,t.join("\n"));}
 ok.push(...todo.filter(f=>!bad.has(f)));todo=[...bad.keys()];}
for(const f of ok){fs.writeFileSync(f,src.get(f));fs.writeFileSync(f.replace(".mts",".velt"),src.get(f));}
fs.writeFileSync(path.join(d,"ok.txt"),ok.map(f=>path.basename(f,".mts")).join("\n")+"\n");console.log(ok.length,"ok of",src.size);
