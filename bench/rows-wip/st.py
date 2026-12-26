import sys; k,tree=sys.argv[1:3]; import subprocess,os,re
D='/home/user/b9'; e={a:b for a,b in os.environ.items() if not a.startswith('VELT_')}; e.update(VELT_BUILD_CACHE=D+'/tmp/stc-'+k,VELT_LINKER='bundled'); v=D+'/r060/velt-0.6.0-x86_64-unknown-linux-gnu/bin/velt' if k=='060' else f'{D}/pk/{k}/bin/veltc'
q=subprocess.run(['strace','-f','-e','trace=execve','-o',D+'/tmp/st',v,'build',tree+'/examples/http_hello.velt','-o',D+'/tr/who'],cwd=tree,env=e,capture_output=True,text=True)
print(k,q.returncode,q.stderr[-300:],[re.search(r'execve\("([^"]+)',l)[1].replace(D,'') for l in open(D+'/tmp/st') if 'execve(' in l and '= 0' in l])
