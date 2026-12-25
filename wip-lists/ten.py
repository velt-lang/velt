import sys,re,collections; exec(open('/tmp/w82t/grp2.py').read().split("A,B=load")[0])
R=[('drop glue of classes (objdrop)',r'glue objdrop$'),('sending an object to a thread (objtransfer, env_transfer, transfer)',r'glue (objtransfer|env_transfer|transfer|dyntransfer|adopt|settle)'),('clone (objclone, clone, env_clone)',r'glue (objclone|clone|env_clone|dynclone)'),('drop, env_drop, queueddrop',r'glue (drop|env_drop|queueddrop|dyndrop)'),('trace, objtrace, manycheck (cycles, sharing)',r'glue (trace|objtrace|manycheck|env_trace)'),('other glue',r'glue '),
('std/net/tls',r'std/net/tls'),('std/crypto',r'std/crypto'),('std/lang/map',r'std/lang/map|std/prelude/map'),('std/net/websocket',r'std/net/websocket'),('std/sync, std/task, tcp_sched, fd_*',r'std/(sync|task|net/tcp|net/fd|net/unix|dev|net/udp)'),('std/encoding, std/cli',r'std/(encoding|cli)|<generated>'),('std/lang/string, bytes, number',r'std/(lang/(string|bytes|number)|text)'),('std/net/url',r'std/net/url'),('std/net/http',r'std/net/http'),('std/compress',r'std/compress'),('std/time',r'std/(time|prelude/date)'),('std/lang/hooks',r'std/lang/hooks'),('other std',r'std/'),('http-server',r'http-server'),('the program',r'.')]
out=collections.OrderedDict((r[0],[]) for r in R)
for a,b in ((sys.argv[1],sys.argv[2]),(sys.argv[3],sys.argv[4])):
    for X in (load(a),log(b)):
        c=collections.defaultdict(lambda:[0,0])
        for f,s in X.items():
            g=group(f)[0]
            k=next(n for n,r in R if re.match(r,g)); c[k][0]+=1;c[k][1]+=s
        for k in out: out[k].append(tuple(c[k]))
for k,v in sorted(out.items(),key=lambda x:-(x[1][1][1]-x[1][0][1]+x[1][3][1]-x[1][2][1])): print(f'{k:68} {v[0][0]:4}->{v[1][0]:4} fn {v[0][1]:6}->{v[1][1]:6} st {v[1][1]-v[0][1]:+6} | {v[2][0]:4}->{v[3][0]:4} fn {v[2][1]:6}->{v[3][1]:6} st {v[3][1]-v[2][1]:+6}')
