/* Compile on Windows or with MinGW:
 *   x86_64-w64-mingw32-gcc -nostdlib -e main hello_console.c -lkernel32 -o hello_console.exe
 */
#include <windows.h>

int main(void) {
    const char msg[] = "Hello from a real x86-64 Windows PE executable running on LFS!\r\n";
    DWORD written = 0;
    HANDLE out = GetStdHandle(STD_OUTPUT_HANDLE);
    WriteFile(out, msg, sizeof(msg) - 1, &written, NULL);
    ExitProcess(0);
    return 0;
}
