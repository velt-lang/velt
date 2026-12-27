#!/bin/bash
# rsd.sh: reng's std with regex_copy called directly, for compilers without its hook
cd /home/user/w; mkdir -p rsd; python3 - <<'P'
import shutil
shutil.rmtree('/home/user/w/rsd/std',ignore_errors=True); shutil.copytree('/home/user/w/reng/std','/home/user/w/rsd/std')
p='/home/user/w/rsd/std/text/regex/regexp.velt'; s=open(p).read()
s=s.replace('hookCall("regex_copy", engine.block)','regexCopy(engine.block)').replace('import { Pattern }','import { regexCopy } from "velt/text/regex/engine";\nimport { Pattern }',1); open(p,'w').write(s)
P
