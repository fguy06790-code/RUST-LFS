/* Windows exceptions: RaiseException with a vectored handler, and a CPU fault
 * (Linux SIGSEGV) delivered to the program as EXCEPTION_ACCESS_VIOLATION. */
#include <setjmp.h>
#include <stdio.h>
#include <windows.h>

static int seen = 0;
static jmp_buf recover;

static LONG CALLBACK handler(PEXCEPTION_POINTERS info) {
    DWORD code = info->ExceptionRecord->ExceptionCode;
    if (code == 0xE0001234) {
        seen++;
        printf("vectored handler saw 0x%08lX with %lu parameter(s), first=%llu\n",
               (unsigned long)code, (unsigned long)info->ExceptionRecord->NumberParameters,
               (unsigned long long)info->ExceptionRecord->ExceptionInformation[0]);
        return EXCEPTION_CONTINUE_EXECUTION;
    }
    if (code == EXCEPTION_ACCESS_VIOLATION) {
        printf("access violation: %s at address 0x%llx\n",
               info->ExceptionRecord->ExceptionInformation[0] ? "write" : "read",
               (unsigned long long)info->ExceptionRecord->ExceptionInformation[1]);
        longjmp(recover, 1);
    }
    return EXCEPTION_CONTINUE_SEARCH;
}

int main(void) {
    PVOID h = AddVectoredExceptionHandler(1, handler);
    ULONG_PTR arg = 99;
    RaiseException(0xE0001234, 0, 1, &arg);
    printf("continued after RaiseException (seen=%d)\n", seen);

    if (setjmp(recover) == 0) {
        volatile int *bad = (int *)(ULONG_PTR)0x10;
        *bad = 1;
        printf("not reached\n");
    } else {
        printf("recovered from the fault\n");
    }
    RemoveVectoredExceptionHandler(h);
    return 0;
}
