#!/bin/bash
# pub.sh: table to the crew page, programs to the branch
cd /home/user/iss
python3 - <<'P'
import glob,collections
R={}
for f in sorted(glob.glob('res[0-9L].tsv')):
  for l in open(f):
    c=(l.rstrip('\n').split('\t')+['','',''])[:4]
    if c[0].isdigit(): R[int(c[0])]=c
closed={int(l.split()[0]) for l in open('closed.log')}
cnt=collections.Counter(c[1] for c in R.values())
o=['# Open issues under 7000, sorted for 0.7.0 (main 879e1d9e8b)','Columns: number, class, one line, program (in branch claude/issues-070-programs, issues-old/progs/). Runner: issues-old/run1.sh.',
 f'Closed: {len(closed)}. Classes: {dict(cnt)}. LATER rows sorted by title alone are only in issues-old/resL.tsv ({sum(1 for l in open("resL.tsv"))}).','']
for k in('MUST','TRACK','OWNER','NICE','SIGX','DUP','DONE','LATER'):
  rows=[c for n,c in sorted(R.items(),reverse=True) if c[1]==k and not(k=='LATER' and 'no program run' in c[2])]
  o.append(f'## {k} ({len(rows)})')
  if k in('LATER','DONE'): o.append(' '.join(c[0]+('' if k=='LATER' or int(c[0]) in closed else '(open)') for c in rows)); continue
  o+=[f'{c[0]} | {c[2][:(300 if k in("MUST","OWNER") else 110)]} | {c[3].split(' ')[0].split(',')[0]}'+(' | closed' if int(c[0]) in closed else '') for c in rows]
open('page.md','w').write('\n'.join(o)+'\n'); print(cnt,len(R))
P
crew memory set velt/issues-070-old --file page.md | head -2
B=/home/user/w/progs-branch; [ -d $B ] || (cd /home/user/velt && git worktree add -q -b claude/issues-070-programs $B origin/main)
mkdir -p $B/issues-old; tar c --exclude=target --exclude=.git progs | tar x -C $B/issues-old/; (cd $B && git rm -rq --cached --ignore-unmatch $(git ls-files issues-old | grep /target/) >/dev/null; find issues-old -type d -name target -prune -exec rm -r {} +); cp *.sh *.py res*.tsv closed.log BRIEF.md $B/issues-old/ ; cd $B; find issues-old -size +200k -delete
git add -A -f issues-old; git -c user.name='Andreas Ekdahl' -c user.email=1434571+andtii@users.noreply.github.com commit -q -m "issues-old: programs of the open issues under 7000, with their output" ; git fetch -q origin claude/issues-070-programs; git -c user.name="Andreas Ekdahl" -c user.email=1434571+andtii@users.noreply.github.com rebase -q FETCH_HEAD; git push -q origin HEAD:claude/issues-070-programs 2>&1 | tail -2; git log -1 --format=%h
