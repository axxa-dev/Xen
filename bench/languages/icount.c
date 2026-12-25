
#include <linux/perf_event.h>
#include <sys/syscall.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <sys/resource.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <fcntl.h>
#include <stdint.h>
static int op(uint64_t c){struct perf_event_attr a;memset(&a,0,sizeof a);a.size=sizeof a;a.type=PERF_TYPE_HARDWARE;a.config=c;a.disabled=1;a.enable_on_exec=1;a.inherit=1;a.exclude_kernel=1;a.exclude_hv=1;return syscall(SYS_perf_event_open,&a,0,-1,-1,0);}
int main(int n,char**v){int p[2];pipe(p);pid_t k=0;int i=op(PERF_COUNT_HW_INSTRUCTIONS),c=op(PERF_COUNT_HW_CPU_CYCLES);if(i<0||c<0){perror("perf");return 2;}
 fcntl(i,F_SETFD,FD_CLOEXEC);fcntl(c,F_SETFD,FD_CLOEXEC);k=fork();if(!k){dup2(open("/dev/null",O_WRONLY),1);execvp(v[1],v+1);_exit(127);}
 int s;struct rusage u;wait4(k,&s,0,&u);uint64_t a=0,b=0;read(i,&a,8);read(c,&b,8);
 printf("%.3f Minstr %.3f Mcycles user=%.3fs rss=%ldK exit=%d\n",a/1e6,b/1e6,u.ru_utime.tv_sec+u.ru_utime.tv_usec/1e6,u.ru_maxrss,WEXITSTATUS(s));return 0;}
