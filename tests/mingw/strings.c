/* String, conversion, sorting and memory functions of the C runtime. */
#include <ctype.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int cmp(const void *a, const void *b) {
    return *(const int *)a - *(const int *)b;
}

int main(void) {
    int v[] = {42, 7, 19, 3, 25};
    qsort(v, 5, sizeof v[0], cmp);
    printf("sorted: %d %d %d %d %d\n", v[0], v[1], v[2], v[3], v[4]);
    int key = 19;
    int *hit = bsearch(&key, v, 5, sizeof v[0], cmp);
    printf("bsearch 19 at index %d\n", hit ? (int)(hit - v) : -1);

    char buf[64];
    snprintf(buf, sizeof buf, "%s-%03d-%.2f", "seal", 7, 2.5);
    printf("snprintf: %s\n", buf);

    int a = 0; double d = 0; char word[16];
    int got = sscanf("  -12 3.75 linux", "%d %lf %15s", &a, &d, word);
    printf("sscanf: %d fields: %d %.2f %s\n", got, a, d, word);

    char *end;
    printf("strtol hex: %ld, strtod: %.3f\n", strtol("0x1f", &end, 16), strtod("1e-3", &end));

    char text[] = "alpha,beta,,gamma";
    for (char *t = strtok(text, ","); t; t = strtok(NULL, ","))
        printf("token: %s\n", t);

    char up[] = "Hello";
    for (char *p = up; *p; p++) *p = (char)toupper((unsigned char)*p);
    printf("upper: %s\n", up);

    char *dyn = malloc(4);
    strcpy(dyn, "abc");
    dyn = realloc(dyn, 32);
    strcat(dyn, "def");
    memmove(dyn + 1, dyn, 3);
    printf("memmove: %s (len %zu)\n", dyn, strlen(dyn));
    free(dyn);
    return 0;
}
