exec(open('who.py').read().split("all_=reach()")[0].replace("obj,fa,fb=sys.argv[1:4]","obj,fa,fb='h15.o','f060.txt','f15.txt'"))
base={y for y in reach() if y in B}
G={'cycle collector (hooks, trace glue)':r'cycle|_G(obj)?trace|_Genv_trace|_Gtracein|weak__trace',
'scoped many-threads check':r'manycheckscoped',
'transfer to another thread (all)':r'_G\w*transfer|_Genv_transf',
'listener handed over by velt dev':r'handover|handedOver',
'address of a listener resolved by name':r'fd__addrN7resolve|resolveHost|getaddr',
'module blocks':r'module_?_?block',
'blocking pool':r'sched__blocking',
'date text (parse)':r'parseDateText|date__text',
'AbortSignal.any / reason':r'AbortSignalM(3any|9reasonNow|10makeReason|9keepFirst)',
'connection limit':r'connection__limit',
'H2 far writer/reader (handler on another worker)':r'far__(writer|reader|body)',
'sort (keys of a record in order)':r'std__?P?.*sort|P4langP4sort|preludeP4sort',
'http1 body desk/open body':r'body__desk|open__body',
'closed sink':r'closed__sink',
'HTTP/2 as a whole':r'P2h2|hpack',
'linger/reset':r'linger',
'source hold':r'source__hold'}
for g,r in G.items():
    c={x for x in E if re.search(r,x)}|{y for v in E.values() for y in v if re.search(r,y)}
    left={y for y in reach(c) if y in B}; gone=base-left
    print(f'{len(gone):5} ({len([x for x in gone if x not in A]):4} new) of which named so {len([x for x in gone if re.search(r,x)]):4}   {g}')
