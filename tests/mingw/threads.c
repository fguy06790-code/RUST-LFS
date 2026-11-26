/* Win32 threads, critical sections, events and interlocked operations. */
#include <process.h>
#include <stdio.h>
#include <windows.h>

static CRITICAL_SECTION cs;
static LONG counter = 0;
static int shared = 0;
static HANDLE ready;

static DWORD WINAPI worker(LPVOID arg) {
    int n = (int)(INT_PTR)arg;
    for (int i = 0; i < 1000; i++) {
        InterlockedIncrement(&counter);
        EnterCriticalSection(&cs);
        shared += n;
        LeaveCriticalSection(&cs);
    }
    return (DWORD)n;
}

static unsigned __stdcall crt_worker(void *arg) {
    (void)arg;
    SetEvent(ready);
    return 5;
}

int main(void) {
    InitializeCriticalSection(&cs);
    HANDLE t[4];
    for (int i = 0; i < 4; i++)
        t[i] = CreateThread(NULL, 0, worker, (LPVOID)(INT_PTR)(i + 1), 0, NULL);
    WaitForMultipleObjects(4, t, TRUE, INFINITE);
    DWORD code = 0;
    GetExitCodeThread(t[3], &code);
    for (int i = 0; i < 4; i++) CloseHandle(t[i]);
    printf("counter=%ld shared=%d last exit code=%lu\n", (long)counter, shared, (unsigned long)code);
    DeleteCriticalSection(&cs);

    ready = CreateEventA(NULL, TRUE, FALSE, NULL);
    HANDLE c = (HANDLE)_beginthreadex(NULL, 0, crt_worker, NULL, 0, NULL);
    DWORD w = WaitForSingleObject(ready, 5000);
    WaitForSingleObject(c, INFINITE);
    GetExitCodeThread(c, &code);
    printf("event %s, _beginthreadex exit code=%lu\n", w == WAIT_OBJECT_0 ? "signaled" : "timeout", (unsigned long)code);
    printf("wait on unsignaled event: %s\n", WaitForSingleObject(CreateEventA(NULL, TRUE, FALSE, NULL), 10) == WAIT_TIMEOUT ? "timeout" : "signaled");
    return 0;
}
