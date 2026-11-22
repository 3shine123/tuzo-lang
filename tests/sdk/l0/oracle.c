#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <math.h>
#include <sys/stat.h>
#include <pthread.h>

static void *identity(void *p) { return p; }

int main(void) {
    struct stat st;
    if (stat(".", &st) < 0) return 1;
    char *p = malloc(sizeof "sdk");
    if (p == NULL) return 2;
    memcpy(p, "sdk", sizeof "sdk");
    size_t n = strlen(p);
    free(p);
    pthread_t t;
    void *out;
    if (pthread_create(&t, NULL, identity, &st) != 0) return 3;
    if (pthread_join(t, &out) != 0 || out != &st) return 4;
    printf("%zu %.1f\n", n, sqrt(13.0 + n));
    return 0;
}
