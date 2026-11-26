/* Basic C runtime startup: argv, printf formatting, exit code. */
#include <stdio.h>
#include <string.h>

int main(int argc, char **argv) {
    printf("hello from Windows: argc=%d\n", argc);
    for (int i = 1; i < argc; i++)
        printf("argv[%d]=%s\n", i, argv[i]);
    printf("%5d|%-5d|%05.1f|%x|%c|%s\n", 42, 7, 3.14159, 255, 'S', "seal");
    printf("argv0 ends with .exe: %s\n", strstr(argv[0], ".exe") ? "yes" : "no");
    return 7;
}
