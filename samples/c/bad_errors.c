/* 실패를 무시하거나, 뜻과 다르게 도는 코드 */
#include <assert.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define SQUARE(x) x * x /* 기대: MacroTrap */
#define CHECK(p) if (!(p)) return -1 /* 기대: MacroTrap */

typedef struct node *node_t; /* 기대: HiddenPointer */

struct node {
    int kind;
    struct node *next;
};

static volatile int stopping;

void log_line(const char *text)
{
    printf(text); /* 기대: FormatString */
}

void on_signal(int sig)
{
    stopping = sig;
    printf("stop %d\n", sig); /* 기대: HandlerWork */
}

int read_number(void)
{
    int n = 0;
    scanf("%d", &n); /* 기대: IgnoredResult */
    return n;
}

void drop_root(int uid)
{
    setuid(uid); /* 기대: IgnoredResult */
}

char *widen(char *buf, size_t n)
{
    buf = realloc(buf, n); /* 기대: IgnoredResult */
    return buf;
}

int is_admin(const char *user, int level)
{
    if (user == "root") /* 기대: OddCondition */
        return 1;
    if (level = 9) /* 기대: OddCondition */
        return 1;
    return 0;
}

int flags_set(int flags)
{
    if (flags & 4 == 4) /* 기대: OddCondition */
        return 1;
    return 0;
}

void spin(int n)
{
    while (n > 0); /* 기대: OddCondition */
        n--;
}

int weight(int kind)
{
    int w = 0;
    switch (kind) {
    case 1:
        w += 10; /* 기대: 빠진 break */
    case 2:
        w += 20;
        break;
    default:
        w = 1;
    }
    return w;
}

int make_token(void)
{
    int token = rand(); /* 기대: WeakSecurity */
    return token;
}

int retry(int n)
{
again:
    n--;
    if (n > 3)
        goto again; /* 기대: JumpBack */
    return n;
}

int open_port(int fd)
{
    int r = fd;
#ifdef __linux__ /* 기대: IfdefInBody */
    r += 1;
#endif
#ifdef __APPLE__ /* 기대: IfdefInBody */
    r += 2;
#endif
#if defined(_WIN32) /* 기대: IfdefInBody */
    r += 3;
#endif
    return r;
}

int main(void)
{
    signal(SIGINT, on_signal);
    log_line("start");
    drop_root(1);
    spin(0);
    free(widen(NULL, 8));
    CHECK(stopping == 0);
    return read_number() + is_admin("a", 1) + flags_set(1) + weight(2) + make_token() + retry(2) + open_port(3) + SQUARE(3);
}
