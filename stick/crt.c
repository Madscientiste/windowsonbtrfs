// The few pieces Microsoft's C runtime normally adds to a program.
typedef unsigned long long u64;
int _fltused = 1;
unsigned _tls_index = 0;
#pragma section(".tls", read, write)
#pragma section(".tls$ZZZ", read, write)
#pragma section(".rdata$T", read)
__declspec(allocate(".tls")) char _tls_start[8] = {0};
__declspec(allocate(".tls$ZZZ")) char _tls_end[8] = {0};
struct tlsdir { void *start, *end, *index, *callbacks; unsigned zero, flags; };
__declspec(allocate(".rdata$T")) const struct tlsdir _tls_used = { _tls_start, _tls_end, &_tls_index, 0, 0, 0 };
#pragma comment(linker, "/include:_tls_used")
// Touches each new page of a big stack frame; the size is in rax and no register may change.
__attribute__((naked)) void __chkstk(void) {
    __asm__("pushq %rcx\n pushq %rax\n cmpq $0x1000,%rax\n leaq 24(%rsp),%rcx\n jb 2f\n"
            "1: subq $0x1000,%rcx\n testq %rcx,(%rcx)\n subq $0x1000,%rax\n cmpq $0x1000,%rax\n ja 1b\n"
            "2: subq %rax,%rcx\n testq %rcx,(%rcx)\n popq %rax\n popq %rcx\n ret");
}
int main(int, char **);
int _configure_narrow_argv(int);
int _initialize_narrow_environment(void);
int *__p___argc(void);
char ***__p___argv(void);
void exit(int);
void start(void) {
    _configure_narrow_argv(1);
    _initialize_narrow_environment();
    exit(main(*__p___argc(), *__p___argv()));
}
