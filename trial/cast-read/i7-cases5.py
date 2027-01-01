from pathlib import Path
src = """class Tags extends Set<string> { label = "news"; }
class More extends Map<number, string> { label = "words"; }
const tags = new Tags();
tags.add("green");
const more = new More();
more.set(1, "blue");
"""
body = """
console.log(s.has("green"), s.size, s instanceof Tags, s instanceof Set);
console.log(m.get(1), m.size, m instanceof More, m instanceof Map);
console.log(JSON.stringify(s), JSON.stringify(m));
"""
for k, prog in {
"direct":'const s = structuredClone(tags);\nconst m = structuredClone(more);'+body,
"baseview":'function copy(tags: Set<string>, more: Map<number, string>): void {\nconst s = structuredClone(tags);\nconst m = structuredClone(more);'+body+'}\ncopy(tags, more);\n',
"spread":'console.log(JSON.stringify(structuredClone({ ...tags })), JSON.stringify(structuredClone({ ...more })));\n'
}.items():
    for ext in ('.velt','.mts'):
        Path(k+ext).write_text(src + prog)
