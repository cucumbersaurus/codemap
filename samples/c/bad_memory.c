/* 메모리를 잘못 다루는 코드. "기대:" 가 적힌 줄에서 그 경고가 나와야 한다. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

struct packet {
    int len;
    char *body;
};

struct packet *packet_new(int len)
{
    struct packet *p = malloc(sizeof(*p));
    p->len = len; /* 기대: NullDeref */
    p->body = NULL;
    return p;
}

int first_byte(const char *path)
{
    FILE *f = fopen(path, "rb");
    int c = fgetc(f); /* 기대: NullDeref */
    fclose(f);
    return c;
}

size_t home_len(void)
{
    const char *home = getenv("HOME");
    return strlen(home); /* 기대: NullDeref */
}

int late_check(struct packet *p)
{
    int n = p->len; /* 기대: NullDeref */
    if (p == NULL)
        return -1;
    return n * 2;
}

void session_close(struct packet *p)
{
    free(p->body);
    free(p);
    printf("closed %d\n", p->len); /* 기대: Lifetime */
}

void twice(char *buf, int bad)
{
    if (bad) {
        free(buf);
    }
    free(buf); /* 기대: Lifetime */
}

char *label(int id)
{
    char text[32];
    snprintf(text, sizeof(text), "id-%d", id);
    return text; /* 기대: Lifetime */
}

void greet(const char *name)
{
    char line[64];
    strcpy(line, "hello ");
    strcat(line, name); /* 기대: Bounds */
    puts(line);
}

void ask(void)
{
    char word[16];
    if (scanf("%s", word) == 1) /* 기대: Bounds */
        puts(word);
}

int total(void)
{
    int table[8] = {0};
    int sum = 0;
    for (int i = 0; i <= 8; i++)
        sum += table[i]; /* 기대: Bounds */
    return sum;
}

void scratch(int n)
{
    char tmp[n]; /* 기대: Bounds */
    memset(tmp, 0, n);
    puts(tmp);
}

struct packet *packets(size_t count)
{
    return malloc(count * sizeof(struct packet)); /* 기대: SizeMath */
}

char *copy_name(const char *name)
{
    char *out = malloc(strlen(name)); /* 기대: SizeMath */
    if (!out)
        return NULL;
    strcpy(out, name); /* 기대: Bounds */
    return out;
}

void wipe(int *values)
{
    memset(values, 0, sizeof(values)); /* 기대: SizeMath */
}

int pick(int mode)
{
    int result;
    if (mode == 1)
        printf("%d\n", result); /* 기대: Uninit */
    result = mode;
    return result;
}

int load(const char *path, int want)
{
    char *buf = malloc(256);
    if (!buf)
        return -1;
    FILE *f = fopen(path, "rb");
    if (!f)
        return -2; /* 기대: LeakPath */
    size_t n = fread(buf, 1, 256, f);
    fclose(f);
    free(buf);
    return n == (size_t)want;
}

int main(int argc, char **argv)
{
    struct packet *p = packet_new(argc);
    late_check(p);
    twice(strdup("x"), 0);
    session_close(p);
    greet(argv[0]);
    ask();
    scratch(argc);
    wipe(&argc);
    free(packets(3));
    free(copy_name(argv[0]));
    puts(label(3));
    return first_byte(argv[0]) + (int)home_len() + total() + pick(1) + load(argv[0], 3);
}
