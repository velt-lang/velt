import sys; sys.path.insert(0,'/tmp/claude-0/-home-user-velt/6ae774bd-ea9c-5f3b-8270-3e012a955150/scratchpad'); from bis import *
import re
sq='import { open, Database } from "velt/db/sqlite";\nconst db = open(":memory:");\n'
cnt('console.log(process.env.HOME);\n','process.env')
cnt(sq+'const r = db.prepare("insert into t values (:a)").runWith({ a: "x" });\nconsole.log(r.lastInsertRowid);\n','sqlite: runWith')
cnt(sq+'type Row = { id: i64; user: string };\nconst rows: Row[] = db.prepare("select 1").allWith({ room: "r" });\nconsole.log(rows.length);\n','sqlite: allWith')
cnt('import { hmacSha256 } from "velt/crypto";\nimport { hexEncode, utf8Encode } from "velt/encoding";\nconsole.log(hexEncode(hmacSha256(utf8Encode("a"), utf8Encode("b"))));\n','hmac')
cnt('import { readFileSync, existsSync } from "velt/fs";\nconsole.log(existsSync("x"), readFileSync("y"));\n','fs')
full=open(D+'/st/chat/server.velt').read()
stub='''class Ran { lastInsertRowid: i64 = 0; }
class Stmt {
  runWith(p: { room: string; user: string; text: string; ts: i64 }): Ran { return new Ran(); }
  allWith(p: { room: string }): Row[] { return []; }
}
class Database { prepare(s: string): Stmt { return new Stmt(); } exec(s: string) {} }
function open(p: string): Database { return new Database(); }
'''
nosql=full.replace('import { open, Database } from "velt/db/sqlite";\n','').replace('type Row =',stub+'type Row =',1)
cnt(nosql,'server without sqlite')
noall=full.replace('const rows: Row[] = db.prepare(HISTORY).allWith({ room: room });','const rows: Row[] = [];'); cnt(noall,'server without allWith')
norun=full.replace('const r = db.prepare(INSERT).runWith({ room: room, user: user, text: text, ts: ts });','const r = { lastInsertRowid: 1 as i64 };'); cnt(norun,'server without runWith')
cnt(noall.replace('const r = db.prepare(INSERT).runWith({ room: room, user: user, text: text, ts: ts });','const r = { lastInsertRowid: 1 as i64 };'),'server without both')
cnt(full.replace('process.env.DB ?? ','').replace('process.env.HOST ?? ','').replace('process.env.TLS_CERT','null as string | null').replace('process.env.TLS_KEY','null as string | null'),'server without process.env.X')
