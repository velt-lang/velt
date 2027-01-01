#include <stdio.h>
#include <string.h>
int __android_log_write(int p,const char*t,const char*m){FILE*f=fopen("/g/log.txt","a");fprintf(f,"%c %s|%zu|%.60s|%s\n",p==4?'I':p==6?'E':'?',t?t:"(null)",strlen(m),m,strlen(m)>60?m+strlen(m)-3:"");fclose(f);return 1;}
