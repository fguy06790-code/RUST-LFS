/* Compile on Windows or with MinGW:
 *   x86_64-w64-mingw32-gcc -mwindows -nostdlib -e WinMainCRTStartup hello_gui.c -luser32 -lgdi32 -lkernel32 -o hello_gui.exe
 */
#include <windows.h>

static LRESULT CALLBACK WndProc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    switch (msg) {
    case WM_PAINT: {
        PAINTSTRUCT ps;
        HDC hdc = BeginPaint(hwnd, &ps);

        HBRUSH header = CreateSolidBrush(RGB(0x11, 0x44, 0xAA));
        RECT rc = { 0, 0, 520, 56 };
        FillRect(hdc, &rc, header);
        DeleteObject(header);

        const char title[] = "Windows PE32+ GUI running on Linux From Scratch!";
        SetTextColor(hdc, RGB(0xFF, 0xFF, 0xFF));
        TextOutA(hdc, 20, 20, title, sizeof(title) - 1);

        const char body[] = "Loaded by peloader (Rust) + peloader-gui (X11). Close window to exit.";
        SetTextColor(hdc, RGB(0x20, 0x20, 0x20));
        TextOutA(hdc, 20, 90, body, sizeof(body) - 1);

        EndPaint(hwnd, &ps);
        return 0;
    }
    case WM_DESTROY:
        PostQuitMessage(0);
        return 0;
    default:
        return DefWindowProcA(hwnd, msg, wp, lp);
    }
}

void WinMainCRTStartup(void) {
    WNDCLASSEXA wc = {0};
    wc.cbSize = sizeof(wc);
    wc.lpfnWndProc = WndProc;
    wc.hbrBackground = (HBRUSH)(COLOR_WINDOW + 1);
    wc.lpszClassName = "LfsPeGuiClass";
    RegisterClassExA(&wc);

    HWND hwnd = CreateWindowExA(
        0, "LfsPeGuiClass", "LFS PE Loader — Native Win32 Window",
        WS_OVERLAPPEDWINDOW, 120, 120, 520, 240,
        NULL, NULL, NULL, NULL
    );
    ShowWindow(hwnd, SW_SHOW);

    MSG msg;
    while (GetMessageA(&msg, NULL, 0, 0) > 0) {
        TranslateMessage(&msg);
        DispatchMessageA(&msg);
    }
    ExitProcess(0);
}
