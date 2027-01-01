#include "kernels.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <inttypes.h>
static char *at; static double d(void){ uint64_t u=strtoull(strtok(NULL," \n"),0,16); double x; memcpy(&x,&u,8); return x; }
static void show(double x){ uint64_t u; memcpy(&u,&x,8); if(x!=x) printf(" nan"); else printf(" %" PRIx64,u); }
#define ARR(T,a) size_t a##n=(size_t)d(); T *a=calloc(a##n+1,sizeof(T)); for(size_t i=0;i<a##n;i++) a[i]=(T)d();
#define ALL(a) for(size_t i=0;i<a##n;i++) show((double)a[i]); free(a);
int main(int c,char**v){ static char line[1<<16]; FILE*f=fopen(v[1],"r"); while(fgets(line,sizeof line,f)){ char*n=strtok(line," \n"); printf("%s",n);
 if(!strcmp(n,"mean")){size_t k=(size_t)d();ARR(double,a) show(mean(a,an,k));free(a);}
 else if(!strcmp(n,"saxpy")){float k=(float)d();ARR(float,o)ARR(float,x) saxpy(o,on,x,xn,k);printf(" -");ALL(o)free(x);}
 else if(!strcmp(n,"single")){float k=(float)d();ARR(float,o)ARR(float,x) single(o,on,x,xn,k);printf(" -");ALL(o)free(x);}
 else if(!strcmp(n,"hash")){int32_t s=(int32_t)d();ARR(uint8_t,a) show(hash(a,an,s));free(a);}
 else if(!strcmp(n,"mandel")){double x=d(),y=d();show(mandel(x,y,(int32_t)d()));}
 else if(!strcmp(n,"calls"))show(calls((int32_t)d()));
 else if(!strcmp(n,"order")){ARR(uint32_t,a) show(order(a,an));ALL(a)}
 else if(!strcmp(n,"odd")){double i_=d(),w=d();ARR(double,a) show(odd(a,an,i_,w));ALL(a)}
 else if(!strcmp(n,"ints")){double k=d();ARR(int32_t,a) show(ints(a,an,k));ALL(a)}
 else if(!strcmp(n,"shape"))show(shape(d()));
 else if(!strcmp(n,"pixels")){int32_t w=(int32_t)d(),h=(int32_t)d();ARR(uint8_t,a) pixels(a,an,w,h);printf(" -");ALL(a)}
 else if(!strcmp(n,"divided")){size_t a=(size_t)d();uint32_t b=(uint32_t)d();show(divided(a,b,d()));}
 else if(!strcmp(n,"chosen")){double x=d();show(chosen(x,(int32_t)d()));}
 else if(!strcmp(n,"mixed")){double m=d();int32_t k=(int32_t)d();ARR(double,a)ARR(int32_t,b)ARR(uint8_t,e) show(mixed(a,an,b,bn,e,en,m,k));ALL(a)ALL(b)ALL(e)}
 else if(!strcmp(n,"nested")){int32_t w=(int32_t)d(),h=(int32_t)d();double b=d();ARR(uint8_t,a)ARR(double,x) show(nested(a,an,x,xn,w,h,b));ALL(a)free(x);}
 else if(!strcmp(n,"while_"))show(while_(d()));
 printf("\n");} return 0;}
