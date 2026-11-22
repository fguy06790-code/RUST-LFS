/* Compile on Windows or with MinGW:
 *   x86_64-w64-mingw32-gcc -mwindows -nostdlib -e WinMainCRTStartup hello_msgbox.c -luser32 -lkernel32 -o hello_msgbox.exe
 */
#include <windows.h>

void WinMainCRTStartup(void) {
    MessageBoxA(
        NULL,
        "Hello from a Windows GUI PE32+ binary!\nRendered natively via peloader-gui (X11) on LFS.",
        "LFS PE Loader — MessageBoxA",
        MB_OK
    );
    ExitProcess(0);
}
