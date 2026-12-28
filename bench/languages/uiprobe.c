// uiprobe NAME CLICK_X CLICK_Y -- program args: what a window costs, seen from outside, the same way for every program.
#include <X11/Xlib.h>
#include <X11/Xutil.h>
#include <X11/extensions/XTest.h>
#include <dirent.h>
#include <fcntl.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
static Display *d;
static double now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1e3 + t.tv_nsec / 1e6;
}
static int quiet(Display *a, XErrorEvent *e) { return 0; }
static unsigned long shot(int x, int y, int w, int h, int *colours) {
    XImage *i = XGetImage(d, DefaultRootWindow(d), x, y, w, h, AllPlanes, ZPixmap);
    if (!i) return 0;
    unsigned long sum = 1469598103934665603ul, first = XGetPixel(i, 0, 0) & 0xffffff;
    int other = 0;
    for (int b = 0; b < h; b++)
        for (int a = 0; a < w; a++) {
            unsigned long p = XGetPixel(i, a, b) & 0xffffff;
            other += p != first;
            sum = (sum ^ p) * 1099511628211ul;
        }
    XDestroyImage(i);
    if (colours) *colours = other;
    return sum;
}
static Window client(Window w, int depth, XWindowAttributes *at) {
    Window r, p, *k = 0, found = 0;
    unsigned n = 0;
    if (!XQueryTree(d, w, &r, &p, &k, &n)) return 0;
    for (unsigned i = 0; i < n && !found; i++) {
        XWindowAttributes a;
        if (XGetWindowAttributes(d, k[i], &a) && a.map_state == IsViewable && a.width >= 300 && a.height >= 200) {
            *at = a;
            found = k[i];
        }
    }
    if (k) XFree(k);
    return found;
}
static long field(int pid, const char *file, const char *key) {
    char path[64], line[256];
    snprintf(path, 64, "/proc/%d/%s", pid, file);
    FILE *f = fopen(path, "r");
    long v = -1;
    while (f && fgets(line, 256, f))
        if (!strncmp(line, key, strlen(key))) v = atol(line + strlen(key));
    if (f) fclose(f);
    return v;
}
static long ticks(int pid) {
    char path[64], line[1024];
    snprintf(path, 64, "/proc/%d/stat", pid);
    FILE *f = fopen(path, "r");
    if (!f) return -1;
    size_t n = fread(line, 1, 1023, f);
    fclose(f);
    line[n] = 0;
    long u = 0, s = 0;
    char *p = strrchr(line, ')');
    if (p) sscanf(p + 2, "%*c %*d %*d %*d %*d %*d %*u %*u %*u %*u %*u %ld %ld", &u, &s);
    return u + s;
}
static long vram(int pid) {
    char dir[64], path[128], line[256];
    snprintf(dir, 64, "/proc/%d/fdinfo", pid);
    DIR *o = opendir(dir);
    struct dirent *e;
    long best = 0;
    while (o && (e = readdir(o))) {
        snprintf(path, 128, "%s/%s", dir, e->d_name);
        FILE *f = fopen(path, "r");
        long here = 0;
        while (f && fgets(line, 256, f)) {
            char *c = strchr(line, ':');
            if (c && (!strncmp(line, "drm-total-vram", 14) || !strncmp(line, "drm-total-gtt", 13) || !strncmp(line, "drm-memory-vram", 15) || !strncmp(line, "drm-memory-gtt", 14)))
                if (!strncmp(line, "drm-memory", 10)) here += atol(c + 1);
        }
        if (f) fclose(f);
        if (here > best) best = here;
    }
    if (o) closedir(o);
    return best;
}
static int order(const void *a, const void *b) {
    double x = *(double *)a - *(double *)b;
    return x < 0 ? -1 : x > 0;
}
int main(int n, char **v) {
    int cx = atoi(v[2]), cy = atoi(v[3]);
    d = XOpenDisplay(0);
    if (!d) return 2;
    XSetErrorHandler(quiet);
    double starts[9], mapped = 0;
    int runs = 7, pid = 0;
    XWindowAttributes at;
    XTestFakeMotionEvent(d, 0, 1, 1, 0);
    for (int r = 0; r < runs; r++) {
        double t0 = now();
        pid = fork();
        if (!pid) {
            int null = open("/dev/null", O_WRONLY);
            if (!getenv("LOUD")) dup2(null, 1), dup2(null, 2);
            execvp(v[5], v + 5);
            _exit(127);
        }
        Window w = 0;
        while (!(w = client(DefaultRootWindow(d), 0, &at)) && now() - t0 < 15000) usleep(200);
        if (!w) {
            printf("%s: no window\n", v[1]);
            kill(pid, 9);
            return 1;
        }
        mapped = now() - t0;
        int colours = 0;
        while (now() - t0 < 15000) {
            shot(at.x + 20, at.y + 20, at.width - 40, 60, &colours);
            if (colours > 100) break;
            usleep(200);
        }
        starts[r] = now() - t0;
        if (r < runs - 1) {
            usleep(200000);
            kill(pid, 15);
            waitpid(pid, 0, 0);
            usleep(150000);
        }
    }
    qsort(starts, runs, sizeof(double), order);
    usleep(1500000);
    long idle = ticks(pid);
    sleep(3);
    idle = ticks(pid) - idle;
    XTestFakeMotionEvent(d, 0, at.x + cx, at.y + cy, 0);
    XSync(d, 0);
    usleep(600000);
    double answer[41];
    int answered = 0;
    long busy = ticks(pid);
    for (int i = 0; i < 41; i++) {
        unsigned long was = shot(at.x + cx - 24, at.y + cy - 12, 48, 24, 0), is = was;
        double t = now();
        XTestFakeButtonEvent(d, 1, 1, 0);
        XTestFakeButtonEvent(d, 1, 0, 0);
        XSync(d, 0);
        while ((is = shot(at.x + cx - 24, at.y + cy - 12, 48, 24, 0)) == was && now() - t < 1000) usleep(100);
        if (is != was) answer[answered++] = now() - t;
        usleep(400000 + (i * 7919) % 17000);
    }
    busy = ticks(pid) - busy;
    qsort(answer, answered, sizeof(double), order);
    printf("%s: first frame ms p50=%.0f min=%.0f | click to pixel ms p50=%.1f p95=%.1f (%d/41) | RSS peak=%.1fMB now=%.1fMB private=%.1fMB anon=%.1fMB | threads=%ld | idle CPU ticks in 3s=%ld | CPU ticks for 41 clicks=%ld | GPU mem=%.1fMB | window %dx%d\n", v[1],
           starts[runs / 2], starts[0], answered ? answer[answered / 2] : -1, answered ? answer[answered * 95 / 100] : -1, answered,
           field(pid, "status", "VmHWM:") / 1024., field(pid, "status", "VmRSS:") / 1024.,
           (field(pid, "smaps_rollup", "Private_Clean:") + field(pid, "smaps_rollup", "Private_Dirty:")) / 1024., field(pid, "smaps_rollup", "Anonymous:") / 1024.,
           field(pid, "status", "Threads:"), idle, busy, vram(pid) / 1024., at.width, at.height);
    if (getenv("SHOT")) {
        XImage *i = XGetImage(d, DefaultRootWindow(d), at.x, at.y, at.width, at.height, AllPlanes, ZPixmap);
        FILE *f = fopen(getenv("SHOT"), "w");
        fprintf(f, "P6 %d %d 255\n", at.width, at.height);
        for (int y = 0; y < at.height; y++)
            for (int x = 0; x < at.width; x++) {
                unsigned long p = XGetPixel(i, x, y);
                fputc(p >> 16, f), fputc(p >> 8, f), fputc(p, f);
            }
        fclose(f);
    }
    kill(pid, 15);
    waitpid(pid, 0, 0);
    return 0;
}
