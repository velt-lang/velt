"""what a client adds: a small static program that connects to a unix socket, sends its folder and arguments and waits for the answer; and the start of velt's own command, for comparison"""
import subprocess,socket,os,threading,time,statistics as st
D=os.environ['TRIAL']+'/tmp/cl'; os.makedirs(D,exist_ok=True); S=D+'/s'
open(D+'/c.c','w').write('''#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>
int main(int n,char**v){struct sockaddr_un a={.sun_family=AF_UNIX};strcpy(a.sun_path,"'''.replace("'''","")+S+'''");int f=socket(AF_UNIX,SOCK_STREAM,0);if(connect(f,(void*)&a,sizeof a))return 1;char b[4096];getcwd(b,2000);strcat(b," build main.velt -o app\\n");if(write(f,b,strlen(b))<0)return 2;int r=read(f,b,sizeof b);if(r>0&&write(1,b,r)<0)return 3;return 0;}
''')
subprocess.run(['gcc','-O2','-o',D+'/c',D+'/c.c'],check=True)
try: os.unlink(S)
except FileNotFoundError: pass
s=socket.socket(socket.AF_UNIX); s.bind(S); s.listen(5)
def serve():
    while True:
        c,_=s.accept(); c.recv(4096); c.sendall(b'done\\n'); c.close()
threading.Thread(target=serve,daemon=True).start()
def t(a,n=41):
    r=[]
    for i in range(n): x=time.perf_counter(); q=subprocess.run(a,capture_output=True); r.append((time.perf_counter()-x)*1000); assert q.returncode==0
    return f'{st.median(r):.1f} ms (best {min(r):.1f})'
print('a process that does nothing (/bin/true):',t(['/bin/true'])); print('small client, there and back:',t([D+'/c']))
for k in ('trn',): print('bin/velt --version (the command written in Velt, starts veltc):',t([fos.environ['TRIAL']+'/pk/{k}/bin/velt','--version'])); print('bin/veltc --version (the compiler alone):',t([f'{os.environ["TRIAL"]}/pk/{k}/bin/veltc','--version']))
