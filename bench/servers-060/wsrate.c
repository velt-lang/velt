// wsload port conns secs: each connection sends a masked text frame of 32 bytes and waits for its echo.
// Prints: messages per second, p50 and p99 in us, errors.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <time.h>
#include <sys/socket.h>
#include <sys/epoll.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <arpa/inet.h>
typedef struct { int fd, got; double t; } C;
static double now(void){ struct timespec t; clock_gettime(CLOCK_MONOTONIC,&t); return t.tv_sec*1e6+t.tv_nsec/1e3; }
static unsigned H[1000001];
int main(int c,char**v){
  int port=atoi(v[1]),n=atoi(v[2]); double secs=atof(v[3]),rate=c>4?atof(v[4]):0; int*Q=malloc(sizeof(int)*(n+1)),qh=0,qn=0;
  C*cs=calloc(n,sizeof(C)); int ep=epoll_create1(0);
  struct sockaddr_in a={.sin_family=AF_INET,.sin_port=htons(port)}; a.sin_addr.s_addr=htonl(INADDR_LOOPBACK);
  char hs[300]; int hl=sprintf(hs,"GET /ws HTTP/1.1\r\nHost: 127.0.0.1:%d\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",port);
  unsigned char fr[38]={0x81,0x80|32,1,2,3,4}; char want[34]; want[0]=(char)0x81; want[1]=32;
  for(int i=0;i<32;i++){ want[2+i]='a'+i%26; fr[6+i]=want[2+i]^(1+i%4); }
  for(int i=0;i<n;i++){
    int f=socket(AF_INET,SOCK_STREAM,0),o=1; setsockopt(f,IPPROTO_TCP,TCP_NODELAY,&o,sizeof o);
    if(connect(f,(void*)&a,sizeof a)){perror("connect");return 1;}
    if(write(f,hs,hl)!=hl) return 1;
    char b[2048]; int g=0; while(1){ int r=read(f,b+g,sizeof b-1-g); if(r<=0){puts("no upgrade");return 1;} g+=r; b[g]=0; if(strstr(b,"\r\n\r\n")) break; }
    if(!strstr(b," 101 ")){printf("no 101: %s\n",b);return 1;}
    cs[i].fd=f; struct epoll_event e={.events=EPOLLIN,.data.u32=i}; epoll_ctl(ep,EPOLL_CTL_ADD,f,&e);
  }
  double b0=now(),end=b0+secs*1e6; long done=0,err=0;
  double nx=now(); for(int i=0;i<n;i++){ if(rate>0){Q[(qh+qn++)%n]=i;continue;} cs[i].t=now(); if(write(cs[i].fd,fr,38)!=38) err++; }
  struct epoll_event ev[256]; char b[256];
  while(now()<end){
    if(rate>0){ double t=now(); while(qn&&nx<=t){ C*s=&cs[Q[qh]]; qh=(qh+1)%n; qn--; s->t=nx; nx+=1e6/rate; if(write(s->fd,fr,38)!=38) err++; } }
    int k=epoll_wait(ep,ev,256,rate>0?0:100);
    for(int j=0;j<k;j++){ C*s=&cs[ev[j].data.u32]; int r=read(s->fd,b,sizeof b);
      if(r<=0){err++; epoll_ctl(ep,EPOLL_CTL_DEL,s->fd,0); continue;}
      if(s->got+r>34||memcmp(b,want+s->got,r)){err++; }
      s->got+=r; if(s->got<34) continue;
      s->got=0; double t=now(); long us=t-s->t; if(us<0)us=0; H[us>1000000?1000000:us]++; done++; s->t=t; if(rate>0){Q[(qh+qn++)%n]=ev[j].data.u32; continue;}
      if(write(s->fd,fr,38)!=38) err++;
    }
  }
  double el=(now()-b0)/1e6; long p=0; int p50=-1,p99=-1;
  for(int i=0;i<=1000000;i++){ p+=H[i]; if(p50<0&&p*2>=done)p50=i; if(p99<0&&p*100>=done*99){p99=i;break;} }
  printf("%ld %.1f %d %d %ld\n",done,done/el,p50,p99,err); return 0; }
