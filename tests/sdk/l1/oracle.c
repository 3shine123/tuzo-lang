#include <dirent.h>
#include <stdio.h>
#include <time.h>
#include <unistd.h>

int main(void) {
    if (time(NULL) == (time_t)-1 || access(".", F_OK) != 0) return 1;
    DIR *d = opendir(".");
    if (d == NULL) return 2;
    const struct dirent *entry = readdir(d);
    int available = entry != NULL;
    if (closedir(d) != 0 || !available) return 3;
    printf("files ok\n");
    return 0;
}
