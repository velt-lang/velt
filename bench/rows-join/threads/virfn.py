# virfn.py <a.vir> <b.vir>: the functions of two VIR files by name, with the numbers of functions, aggregates and data left out
import re,sys,collections
def fns(p):
    s=open(p,errors='replace').read(); out=collections.Counter(); names={}
    agg=dict(re.findall(r'^agg#(\d+) (.*)$',s,re.M))
    ext={}
    fn=dict(re.findall(r'^fn#(\d+) \w+ ([^\s(]+)\(',s,re.M)); ex=dict(re.findall(r'^extern#(\d+) ([^\s(]+)',s,re.M))
    def res(t,d=0):
        t=re.sub(r'agg#(\d+)',lambda m:'agg<'+(re.sub(r'agg#\d+','agg',agg.get(m[1],'?')))+'>',t)
        t=re.sub(r'fn#(\d+)',lambda m:'fn<'+fn.get(m[1],'?')+'>',t); t=re.sub(r'(data|str|global|vtable|const|static)#\d+',r'\1#',t); return t
    blocks=re.split(r'^(?=fn#\d+ )',s,flags=re.M)
    for b in blocks[1:]:
        n=b.split('(')[0].split(' ',1)[1].split()[-1]; names[n]=res(b)
    names['(rest)']='\n'.join(sorted(res(l) for l in blocks[0].split('\n')))
    return names
if __name__=='__main__':
    a,b=fns(sys.argv[1]),fns(sys.argv[2])
    print(len(a),len(b),'only a',[n for n in a if n not in b][:9],'only b',[n for n in b if n not in a][:9])
    d=[n for n in a if n in b and a[n]!=b[n]]; print('differ',len(d),d[:9])
    import difflib
    for n in d[:int(sys.argv[3]) if len(sys.argv)>3 else 2]: print('\n'.join(l[:200] for l in list(difflib.unified_diff(a[n].split('\n'),b[n].split('\n'),n=1,lineterm=''))[:24]))
