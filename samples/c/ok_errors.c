/* bad_errors.c 와 비슷하지만 괜찮은 코드 */
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define KIB(n) ((n) * 1024)
#define SWAP(a, b)      \
    do {                \
        int t_ = (a);   \
        (a) = (b);      \
        (b) = t_;       \
    } while (0)
#define VERSION "1.2"

typedef int (*handler_fn)(int);
typedef struct point {
    int x, y;
} point_t;

static volatile sig_atomic_t stop_flag;

static void on_term(int sig)
{
    (void)sig;
    stop_flag = 1;
}

static void say(const char *text)
{
    printf("%s\n", text);
    fputs(VERSION "\n", stderr);
}

static int read_count(void)
{
    int n;

    if (scanf("%d", &n) != 1)
        return -1;
    return n;
}

static int read_word(char *out, size_t cap)
{
    char word[16];

    if (scanf("%15s", word) != 1)
        return -1;
    snprintf(out, cap, "%s", word);
    return 0;
}

static int cost(int kind)
{
    int w = 0;

    switch (kind) {
    case 1:
    case 2:
        w = 5;
        break;
    case 3:
        w = 6;
        /* fall through */
    case 4:
        w += 1;
        break;
    case 5:
        return 9;
    default:
        w = 1;
    }
    return w;
}

static int count_lines(FILE *f)
{
    int c, n = 0;

    while ((c = fgetc(f)) != EOF)
        if (c == '\n')
            n++;
    return n;
}

static int same(const char *a, const char *b, int flags)
{
    if (strcmp(a, b) == 0)
        return 1;
    if ((flags & 4) == 4)
        return 1;
    return 0;
}

/* 게임 주사위는 짐작할 수 있어도 된다 */
static int roll_dice(void)
{
    return rand() % 6 + 1;
}

static int apply(handler_fn fn, point_t p)
{
    SWAP(p.x, p.y);
    return fn(p.x) + KIB(p.y);
}

int main(void)
{
    char word[16];

    signal(SIGTERM, on_term);
    say("start");
    if (read_word(word, sizeof(word)) < 0)
        return 1;
    return read_count() + cost(3) + count_lines(stdin) + same("a", word, 1) + roll_dice() + apply(cost, (point_t){1, 2}) + stop_flag;
}
