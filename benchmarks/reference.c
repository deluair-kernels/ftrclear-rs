#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec + 1e-9*t.tv_nsec;
}

int main(void) {
    FILE *f = fopen("target/flows.bin","rb");
    double header[3];
    if (!f || fread(header,8,3,f)!=3) return 1;
    size_t m=header[0], n=header[1], k=header[2], count=m*n+k*(m+1);
    double *a=malloc(count*sizeof(double));
    if (!a || fread(a,8,count,f)!=count) return 1;
    fclose(f);
    for (int run=0;run<10;run++) {
        double t=now(), forward=0, reverse=0;
        for(size_t o=0;o<k;o++){
            const double *event=a+m*n+o*(m+1);
            size_t l=event[0];
            for(size_t i=0;i<m;i++){
                if(i==l) continue;
                double p[8]={0}, q[8]={0};
                size_t j=0;
                for(;j+8<=n;j+=8){
                    for(size_t h=0;h<8;h++){
                        double x=a[i*n+j+h]+event[i+1]*a[l*n+j+h];
                        p[h]+=x>0?x:0;
                        q[h]+=x<0?-x:0;
                    }
                }
                for(;j<n;j++){
                    double x=a[i*n+j]+event[i+1]*a[l*n+j];
                    p[0]+=x>0?x:0;
                    q[0]+=x<0?-x:0;
                }
                double pos=0,neg=0;
                for(int h=0;h<8;h++){pos+=p[h];neg+=q[h];}
                forward+=pos; reverse+=neg;
            }
        }
        double dt=now()-t;
        if(run) printf("%.12g %.17g %.17g\n",dt,forward,reverse);
    }
    free(a);
}
