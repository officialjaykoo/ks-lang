#include <errno.h>
#include <dirent.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <os/os_sync_wait_on_address.h>
#include <os/clock.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stddef.h>
#include <sys/event.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>
#define A(x) _Static_assert(x, #x);
A(EPERM==1) A(EACCES==13) A(EAGAIN==35) A(EPIPE==32) A(EADDRINUSE==48) A(ENETRESET==52) A(ECONNABORTED==53) A(ECONNRESET==54) A(ETIMEDOUT==60) A(ECONNREFUSED==61) A(EINPROGRESS==36) A(EINTR==4) A(EEXIST==17)
A(F_SETFD==2) A(FD_CLOEXEC==1) A(F_GETFL==3) A(F_SETFL==4) A(O_NONBLOCK==4) A(MSG_NOSIGNAL==0x80000)
A(SOL_SOCKET==0xFFFF) A(SO_REUSEADDR==4) A(SO_ERROR==0x1007) A(SO_RCVTIMEO==0x1006) A(SO_SNDTIMEO==0x1005) A(TCP_NODELAY==1) A(IPPROTO_TCP==6)
A(AF_INET==2) A(sizeof(struct sockaddr_in)==16) A(offsetof(struct sockaddr_in,sin_family)==1) A(offsetof(struct sockaddr_in,sin_port)==2) A(offsetof(struct sockaddr_in,sin_addr)==4)
A(sizeof(struct timeval)==16) A(offsetof(struct timeval,tv_usec)==8) A(POLLIN==1) A(POLLOUT==4) A(sizeof(struct pollfd)==8)
A(sizeof(struct kevent)==32) A(offsetof(struct kevent,filter)==8) A(offsetof(struct kevent,flags)==10) A(offsetof(struct kevent,fflags)==12) A(offsetof(struct kevent,data)==16) A(offsetof(struct kevent,udata)==24)
A((unsigned short)EVFILT_READ==0xFFFF) A((unsigned short)EVFILT_WRITE==0xFFFE) A((unsigned short)EVFILT_TIMER==0xFFF9) A((unsigned short)EVFILT_USER==0xFFF6)
A((EV_ADD|EV_CLEAR)==0x21) A((EV_ADD|EV_ONESHOT)==0x11) A(NOTE_TRIGGER==0x01000000) A((NOTE_NSECONDS|NOTE_CRITICAL)==0x24) A(EV_EOF==0x8000)
A(CLOCK_UPTIME_RAW==8) A(OS_CLOCK_MACH_ABSOLUTE_TIME==32) A(_SC_NPROCESSORS_ONLN==58) A(RLIMIT_STACK==3) A(sizeof(struct rlimit)==16) A(sizeof(rlim_t)==8)
A(sizeof(pthread_attr_t)==64) A(sizeof(pthread_rwlock_t)<=256) A(sizeof(pthread_key_t)==8) A(sizeof(pthread_t)==8)
A(sizeof(struct stat)<=256) A(offsetof(struct stat,st_mode)==4) A(offsetof(struct stat,st_size)==96) A(offsetof(struct stat,st_mtimespec)==48) A(offsetof(struct dirent,d_name)==21)
A(S_IFMT==0xF000) A(S_IFREG==0x8000) A(SIGILL==4) A(SIGTRAP==5) A(SIGABRT==6) A(SIGFPE==8) A(SIGKILL==9) A(SIGSEGV==11) A(SIGTERM==15)
A(sizeof(clock_t)==8) A(sizeof(mode_t)==2)
