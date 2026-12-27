import io,contextlib,sys
sys.path.insert(0,'/tmp/claude-0/-home-user-velt/6ae774bd-ea9c-5f3b-8270-3e012a955150/scratchpad')
with contextlib.redirect_stdout(io.StringIO()): from sq2 import *
one=('functions/define.velt',lambda s: s.replace('  return name.replace(/[A-Z]/g, (letter) => letter.toLowerCase());','  let out = "";\n  for (const c of name) {\n    out += c >= "A" && c <= "Z" ? c.toLowerCase() : c;\n  }\n  return out;'))
for i in range(2): go('whole, as it is',[]); go('whole, that one line changed',[one])
