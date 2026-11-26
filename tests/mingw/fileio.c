/* C stdio and Win32 file APIs against the Linux file system. */
#include <stdio.h>
#include <string.h>
#include <windows.h>

int main(void) {
    const char *name = "peloader-fileio-test.txt";
    /* Binary mode: text mode writes "\r\n" with Microsoft's msvcrt (as on Windows). */
    FILE *f = fopen(name, "wb");
    if (!f) { puts("fopen failed"); return 1; }
    fprintf(f, "line one\nline %d\n", 2);
    fclose(f);

    char buf[64];
    f = fopen(name, "rb");
    fgets(buf, sizeof buf, f);
    printf("first: %s", buf);
    fseek(f, 0, SEEK_END);
    printf("size: %ld\n", ftell(f));
    fclose(f);

    WIN32_FIND_DATAA fd;
    HANDLE h = FindFirstFileA("peloader-fileio-*.txt", &fd);
    printf("FindFirstFile: %s\n", h != INVALID_HANDLE_VALUE ? fd.cFileName : "(none)");
    if (h != INVALID_HANDLE_VALUE) FindClose(h);

    HANDLE w = CreateFileA(name, GENERIC_WRITE, 0, NULL, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL);
    SetFilePointer(w, 0, NULL, FILE_END);
    DWORD n = 0;
    WriteFile(w, "appended\n", 9, &n, NULL);
    CloseHandle(w);
    printf("WriteFile wrote %lu bytes\n", (unsigned long)n);

    HANDLE r = CreateFileA(name, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    LARGE_INTEGER size;
    GetFileSizeEx(r, &size);
    printf("GetFileSizeEx: %lld\n", (long long)size.QuadPart);
    CloseHandle(r);

    DWORD attrs = GetFileAttributesA(name);
    printf("is directory: %s\n", (attrs & FILE_ATTRIBUTE_DIRECTORY) ? "yes" : "no");
    printf("DeleteFile: %s\n", DeleteFileA(name) ? "ok" : "failed");
    DWORD gone = GetFileAttributesA(name);
    DWORD err = GetLastError();
    printf("missing file attrs: %s (error %lu)\n", gone == INVALID_FILE_ATTRIBUTES ? "invalid" : "present",
           (unsigned long)err);
    return 0;
}
