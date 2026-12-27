/* bad_memory.c 와 비슷해 보이지만 괜찮은 코드. 경고가 나오면 오탐이다. */
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

struct buffer {
    size_t len;
    char *data;
};

struct buffer *buffer_new(size_t len)
{
    struct buffer *b = malloc(sizeof(*b));
    if (!b)
        return NULL;
    b->data = malloc(len);
    if (b->data == NULL) {
        free(b);
        return NULL;
    }
    b->len = len;
    return b;
}

void buffer_free(struct buffer *b)
{
    if (!b)
        return;
    free(b->data);
    b->data = NULL;
    free(b);
}

/* 정리하는 곳을 하나로 모은 리눅스 방식 */
int copy_file(const char *from, const char *to)
{
    int ret = -1;
    char *buf = NULL;
    FILE *in = fopen(from, "rb");
    FILE *out = NULL;
    size_t n;

    if (!in)
        return -errno;
    out = fopen(to, "wb");
    if (!out)
        goto close_in;
    buf = malloc(4096);
    if (!buf)
        goto close_out;
    while ((n = fread(buf, 1, 4096, in)) > 0) {
        if (fwrite(buf, 1, n, out) != n)
            goto free_buf;
    }
    ret = 0;
free_buf:
    free(buf);
close_out:
    fclose(out);
close_in:
    fclose(in);
    return ret;
}

/* 넘겨받은 쪽이 놓아 준다 */
char *join(const char *a, const char *b)
{
    size_t n = strlen(a) + strlen(b) + 1;
    char *out = malloc(n);

    if (out == NULL)
        return NULL;
    snprintf(out, n, "%s%s", a, b);
    return out;
}

/* 길이를 재고 끝 글자까지 잡은 뒤의 strcpy */
char *clone(const char *s)
{
    char *out = malloc(strlen(s) + 1);

    if (out)
        strcpy(out, s);
    return out;
}

/* 하드웨어를 기다리는 빈 반복 */
void wait_ready(const volatile int *ready)
{
    while (!*ready);
}

int sum_table(const int *table, size_t n)
{
    int sum = 0;

    for (size_t i = 0; i < n; i++)
        sum += table[i];
    return sum;
}

/* 해제하고 새로 받은 뒤에 쓴다 */
int refill(struct buffer *b, size_t len)
{
    free(b->data);
    b->data = calloc(len, 1);
    if (!b->data) {
        b->len = 0;
        return -ENOMEM;
    }
    b->data[0] = 'x';
    b->len = len;
    return 0;
}

/* 모든 갈래에서 값을 넣는다 */
int choose(int mode)
{
    int result;

    if (mode == 1)
        result = 10;
    else
        result = 20;
    return result;
}

/* 갈래마다 한 번씩만 놓는다 */
void drop(char *p, int fast)
{
    if (fast) {
        free(p);
        return;
    }
    memset(p, 0, 1);
    free(p);
}

const char *kind_name(int kind)
{
    static char text[16];
    static const char *const names[] = {"file", "dir"};

    if (kind >= 0 && kind < 2)
        return names[kind];
    snprintf(text, sizeof(text), "%d", kind);
    return text;
}

int64_t *grow(int64_t *old, size_t count)
{
    int64_t *next;

    if (count > SIZE_MAX / sizeof(*next))
        return NULL;
    next = realloc(old, count * sizeof(*next));
    if (!next)
        return NULL;
    return next;
}

int main(int argc, char **argv)
{
    struct buffer *b = buffer_new(64);
    char *s = join("a", "b");
    int64_t *v = grow(NULL, 4);

    if (b && refill(b, 32) == 0)
        printf("%zu\n", b->len);
    buffer_free(b);
    if (s)
        puts(s);
    free(s);
    free(clone("x"));
    wait_ready(&argc);
    free(v);
    drop(calloc(1, 1), argc);
    puts(kind_name(argc));
    return copy_file(argv[0], "out") + choose(argc) + sum_table(&argc, 1);
}
