// Probe (#74): price the dynamic-link share of a process start. dlopen()s each argument with
// RTLD_NOW (bionic resolves every relocation at load, like an executable's DT_NEEDED closure) and
// prints the wall time of each, then counts the mapped .so files and exits without calling anything in them.
#include <dlfcn.h>
#include <stdio.h>
#include <string.h>
#include <time.h>

static double now_ms(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * 1e3 + t.tv_nsec / 1e6;
}

int main(int argc, char** argv) {
    double t0 = now_ms();
    for (int i = 1; i < argc; i++) {
        double t = now_ms();
        void* h = dlopen(argv[i], RTLD_NOW);
        fprintf(stderr, "%s %s %.1f ms\n", argv[i], h ? "ok" : dlerror(), now_ms() - t);
        if (!h) return 1;
    }
    double total = now_ms() - t0;
    // Count distinct mapped .so files, to compare the closure size with `screencap`'s.
    FILE* m = fopen("/proc/self/maps", "r");
    char line[1024], last[512] = "";
    int n = 0;
    while (m && fgets(line, sizeof line, m)) {
        char* p = strchr(line, '/');
        if (!p || !strstr(p, ".so")) continue;
        p[strcspn(p, "\n")] = 0;
        if (strcmp(p, last)) { n++; snprintf(last, sizeof last, "%s", p); }
    }
    if (m) fclose(m);
    fprintf(stderr, "total %.1f ms, mapped .so files %d\n", total, n);
    return 0;
}
