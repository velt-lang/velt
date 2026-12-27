import sys; sys.path.insert(0,'/tmp/claude-0/-home-user-velt/6ae774bd-ea9c-5f3b-8270-3e012a955150/scratchpad'); from sq import *
rm=lambda *xs: (lambda s: __import__('functools').reduce(lambda a,x: a.replace(x,''),xs,s))
fnagg=('database.velt',lambda s: cut('  /**\n   * Makes `fn` a function SQL','  /**\n   * The whole database as')(rm('import { Aggregate } from "./aggregate";\n','import { defineAggregate, defineFunction } from "./functions/define";\n','import { FunctionOptions } from "./function_options";\n')(s)))
def nobackup(s):
    s=rm('import { backup as backupOf } from "./backup";\n')(s); import re
    i=s.index('  backup(') if '  backup(' in s else s.index('  async backup('); a=s.rindex('  /**\n',0,i); b=s.index('\n  }\n',i)+5; return s[:a]+s[b:]
go('no function(), aggregate()',[fnagg])
go('no backup()',[('database.velt',nobackup)])
go('neither',[('database.velt',lambda s: nobackup(fnagg[1](s)))])
