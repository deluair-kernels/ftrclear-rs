#define _POSIX_C_SOURCE 200809L
#include <interfaces/highs_c_api.h>
#include <math.h>
#include <float.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1000. + t.tv_nsec * 1e-6;
}

static void *read_items(FILE *f, size_t count, size_t size) {
    void *buf = calloc(count, size);
    if (!buf || fread(buf, size, count, f) != count) exit(1);
    return buf;
}

enum { BLOCK = 64 };

typedef struct {
    size_t begin, end, paths, hours, lines, blocks;
    const double *positive, *negative, *coeff, *states;
    double *out, *bounds;
    size_t *best;
} Job;

static inline void block(const Job *job, size_t i, size_t b, double *peak) {
    size_t n = job->hours, p = job->paths, t = b*BLOCK;
    size_t size = n-t < BLOCK ? n-t : BLOCK;
    double f[BLOCK] = {0}, r[BLOCK] = {0};
    for (size_t j = 0; j < p; ++j) {
        double a = job->coeff[i*p+j];
        const double *x = (a < 0 ? job->negative : job->positive) + j*n+t;
        const double *y = (a < 0 ? job->positive : job->negative) + j*n+t;
        for (size_t k = 0; k < size; ++k) {
            f[k] = fma(fabs(a), x[k], f[k]);
            r[k] = fma(fabs(a), y[k], r[k]);
        }
    }
    for (size_t k = 0; k < size; ++k) {
        if (f[k] > peak[0]) peak[0] = f[k];
        if (r[k] > peak[1]) peak[1] = r[k];
    }
}

static void *scan(void *arg) {
    const Job *job = arg;
    const size_t blocks = job->blocks;
    double guard = 1. + (8.*job->paths+32.)*DBL_EPSILON;
    for (size_t i = job->begin; i < job->end; ++i) {
        double *peak = job->out+2*i;
        peak[0] = peak[1] = 0;
        if (i < job->lines) {
            job->best[2*i] = job->best[2*i+1] = 0;
            for (size_t b = 0; b < blocks; ++b) {
                double *v = job->bounds+2*(i*blocks+b);
                v[0] = v[1] = 0;
                block(job,i,b,v);
                for (size_t k = 0; k < 2; ++k) {
                    if (v[k] > peak[k]) {
                        peak[k] = v[k];
                        job->best[2*i+k] = b;
                    }
                }
            }
        } else {
            const double *s = job->states+3*(i-job->lines);
            size_t line = s[0], lost = s[1], flip = s[2] < 0;
            double d = fabs(s[2]);
            size_t f = job->best[2*line], r = job->best[2*line+1];
            block(job,i,f,peak);
            if (r != f) block(job,i,r,peak);
            for (size_t b = 0; b < blocks; ++b) {
                if (b == f || b == r) continue;
                const double *x = job->bounds+2*(line*blocks+b);
                const double *y = job->bounds+2*(lost*blocks+b);
                if ((x[0]+d*y[flip])*guard+DBL_MIN >= peak[0] ||
                    (x[1]+d*y[1-flip])*guard+DBL_MIN >= peak[1])
                    block(job,i,b,peak);
            }
        }
    }
    return NULL;
}

int main(int argc, char **argv) {
    if (argc != 2) return 1;
    size_t threads = strtoul(argv[1], NULL, 10);
    FILE *in = fopen("target/inputs.bin", "rb"), *out = fopen("target/clang.bin", "wb");
    printf("highs %s\n", Highs_version());
    int dims[7];
    if (!in || !out || !threads || fread(dims, sizeof(int), 7, in) != 7) return 1;
    size_t m = dims[0], n = dims[1], p = dims[2];
    double *pos = read_items(in, n*p, sizeof(double));
    double *neg = read_items(in, n*p, sizeof(double));
    double *coeff = read_items(in, m*p, sizeof(double));
    double *peaks = calloc(2*m, sizeof(double));
    Job *jobs = calloc(threads, sizeof(Job));
    pthread_t *ids = calloc(threads, sizeof(pthread_t));
    size_t lines = dims[6], blocks = (n+BLOCK-1)/BLOCK;
    double *states = read_items(in,3*(m-lines),sizeof(double));
    double *bounds = calloc(2*lines*blocks,sizeof(double));
    size_t *best = calloc(2*lines,sizeof(size_t));
    if (!peaks || !jobs || !ids || !bounds || !best) return 1;
    for (int run = 0; run < 10; ++run) {
        double t = now();
        for (size_t pass = 0; pass < 2; ++pass) {
            size_t first = pass ? lines : 0, last = pass ? m : lines;
            size_t chunk = (last-first+threads-1)/threads;
            for (size_t j = 0; j < threads; ++j) {
                size_t end = first+(j+1)*chunk;
                jobs[j] = (Job){first+j*chunk, end < last ? end : last, p, n, lines,
                                blocks, pos, neg, coeff, states, peaks, bounds, best};
                if (pthread_create(&ids[j], NULL, scan, &jobs[j])) return 1;
            }
            for (size_t j = 0; j < threads; ++j)
                if (pthread_join(ids[j], NULL)) return 1;
        }
        double elapsed = now()-t;
        if (run) {
            printf("screen %.17g\n", elapsed);
            if (fwrite(peaks, sizeof(double), 2*m, out) != 2*m) return 1;
        }
    }
    free(peaks); free(ids); free(jobs); free(pos); free(neg); free(coeff);
    free(states); free(bounds); free(best);

    int cols = dims[3], rows = dims[4], nnz = dims[5];
    double *cost = read_items(in, cols, sizeof(double));
    double *upper = read_items(in, cols, sizeof(double));
    double *rhs = read_items(in, rows, sizeof(double));
    int *start = read_items(in, rows+1, sizeof(int));
    int *indices = read_items(in, nnz, sizeof(int));
    double *values = read_items(in, nnz, sizeof(double));
    fclose(in);
    double *lower = calloc(cols, sizeof(double)), *x = calloc(cols, sizeof(double));
    double *lhs = calloc(rows, sizeof(double));
    if (!lower || !x || !lhs) return 1;
    for (int i = 0; i < rows; ++i) lhs[i] = -INFINITY;
    for (int run = 0; run < 10; ++run) {
        double t = now();
        void *h = Highs_create();
        if (!h || Highs_setBoolOptionValue(h, "output_flag", 0) ||
            Highs_setDoubleOptionValue(h, "primal_feasibility_tolerance", 1e-9) ||
            Highs_setDoubleOptionValue(h, "dual_feasibility_tolerance", 1e-9) ||
            Highs_setDoubleOptionValue(h, "small_matrix_value", 1e-12) ||
            Highs_passLp(h, cols, rows, nnz, kHighsMatrixFormatRowwise,
                         kHighsObjSenseMaximize, 0, cost, lower, upper, lhs, rhs,
                         start, indices, values) < 0 ||
            Highs_run(h) < 0 || Highs_getModelStatus(h) != kHighsModelStatusOptimal ||
            Highs_getSolution(h, x, NULL, NULL, NULL)) return 1;
        double objective = Highs_getObjectiveValue(h);
        Highs_destroy(h);
        double elapsed = now()-t;
        if (run) {
            printf("clear %.17g %.17g\n", elapsed, objective);
            if (fwrite(x, sizeof(double), cols, out) != (size_t)cols) return 1;
        }
    }
    free(cost); free(upper); free(rhs); free(start); free(indices); free(values);
    free(lower); free(x); free(lhs);
    return fclose(out) != 0;
}
