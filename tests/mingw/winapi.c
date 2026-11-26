/* System information, environment, registry, Unicode conversion and child processes. */
#include <stdio.h>
#include <string.h>
#include <wchar.h>
#include <windows.h>

int main(void) {
    OSVERSIONINFOA vi = {sizeof vi};
    GetVersionExA(&vi);
    printf("Windows %lu.%lu build %lu\n", (unsigned long)vi.dwMajorVersion, (unsigned long)vi.dwMinorVersion,
           (unsigned long)vi.dwBuildNumber);

    SYSTEM_INFO si;
    GetSystemInfo(&si);
    printf("page size %lu, cpus >= 1: %s\n", (unsigned long)si.dwPageSize, si.dwNumberOfProcessors >= 1 ? "yes" : "no");

    SetEnvironmentVariableA("SEAL_TEST", "penguin");
    char env[32] = "";
    GetEnvironmentVariableA("SEAL_TEST", env, sizeof env);
    printf("env: %s\n", env);

    HKEY key;
    char product[64] = "";
    DWORD len = sizeof product;
    if (RegOpenKeyExA(HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion", 0, KEY_READ, &key) == ERROR_SUCCESS) {
        RegQueryValueExA(key, "ProductName", NULL, NULL, (BYTE *)product, &len);
        RegCloseKey(key);
    }
    printf("registry ProductName: %s\n", product);

    wchar_t wide[32];
    MultiByteToWideChar(CP_UTF8, 0, "Grüße", -1, wide, 32);
    char back[32];
    WideCharToMultiByte(CP_UTF8, 0, wide, -1, back, sizeof back, NULL, NULL);
    printf("utf8 round trip: %s (%u wide chars)\n", back, (unsigned)wcslen(wide));

    char path[MAX_PATH];
    GetModuleFileNameA(NULL, path, MAX_PATH);
    printf("module path ends with winapi.exe: %s\n", strstr(path, "winapi.exe") ? "yes" : "no");

    LARGE_INTEGER f, c1, c2;
    QueryPerformanceFrequency(&f);
    QueryPerformanceCounter(&c1);
    Sleep(20);
    QueryPerformanceCounter(&c2);
    printf("timer advanced: %s\n", (c2.QuadPart - c1.QuadPart) * 1000 / f.QuadPart >= 15 ? "yes" : "no");

    STARTUPINFOA sinfo = {sizeof sinfo};
    PROCESS_INFORMATION pi;
    char cmd[] = "cmd.exe /c exit 3";
    if (CreateProcessA(NULL, cmd, NULL, NULL, FALSE, 0, NULL, NULL, &sinfo, &pi)) {
        WaitForSingleObject(pi.hProcess, INFINITE);
        DWORD code = 0;
        GetExitCodeProcess(pi.hProcess, &code);
        printf("child process exit code: %lu\n", (unsigned long)code);
        CloseHandle(pi.hProcess);
        CloseHandle(pi.hThread);
    } else {
        printf("CreateProcess failed: %lu\n", (unsigned long)GetLastError());
    }
    return 0;
}
