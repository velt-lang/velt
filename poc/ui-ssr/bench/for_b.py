"""A's benchmark programs for model B: without the variants only A has."""
import re, sys
s = open(sys.argv[1]).read()
if sys.argv[1].endswith("main.velt"):
    s = re.sub(r'import .*"\./(lowered|writer)";\n', "", s).replace("listAsLowered, ", "")
    i = s.index('  if (how == "lowered"'); j = s.index('  return shape == "list" && how == "ui"')
    s = s[:i] + s[j:]
    i = s.index('  if (how == "writer")'); j = s.index('  if (shape == "small-page") {\n    return renderNow')
    s = s[:i] + s[j:]
    s = s.replace('how == "cx" ? page.cxTable(inp.rows) : page.table(inp.rows)', "page.table(inp.rows)")
    s = s.replace('return renderNow(page.deep(), cx)', 'return renderNow(how == "plain" ? page.deepPlain() : page.deep(), cx)')
else:
    i = s.index("/** Gives its number"); j = s.index("async function main()")
    s = s[:i] + s[j:]
    i = s.index('    if (path.startsWith("/test/fails/'); j = s.index("    const n = parseInt(path")
    s = s[:i] + s[j:]
    s = re.sub(r"<><App /><Nest.*?</>", "<App />", s); s = re.sub(r"<><Nest.*?</>", "<App />", s)
    s = s.replace('import { Await, component, type Element } from "ui";\n', "")
open(sys.argv[2], "w").write(s)
