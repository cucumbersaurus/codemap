/* 한 번에 눈에 띄지 않는 메모리 실수 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

static int recent[32];

int read_magic(const char *path, unsigned char *out)
{
    FILE *f = fopen(path, "rb");
    if (!f)
        return -1;
    if (fread(out, 1, 4, f) != 4)
        return -1; /* 기대: LeakPath */
    fclose(f);
    return 0;
}

int first_field(const char *line)
{
    char *work = malloc(64);
    if (!work)
        return -1;
    snprintf(work, 64, "%s", line);
    if (work[0] == '#')
        return 0; /* 기대: LeakPath */
    free(work);
    return 1;
}

char *copy_text(const char *src)
{
    size_t n = strlen(src);
    char *dst = malloc(n); /* 기대: SizeMath */
    if (!dst)
        return NULL;
    memcpy(dst, src, n);
    return dst;
}

const char *tag(int kind)
{
    char text[16];
    snprintf(text, sizeof(text), "t%d", kind);
    char *p = text;
    return p; /* 기대: Lifetime */
}

int sum(const int *v, int n)
{
    int total;
    for (int i = 0; i < n; i++)
        total += v[i]; /* 기대: Uninit */
    return total;
}

void forget(void)
{
    for (int i = 0; i <= 32; i++)
        recent[i] = 0; /* 기대: Bounds */
}

int open_port(const struct sockaddr *addr, socklen_t len)
{
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    if (fd < 0)
        return -1;
    if (bind(fd, addr, len) < 0)
        return -1; /* 기대: LeakPath */
    if (listen(fd, 16) < 0) {
        close(fd);
        return -1;
    }
    return fd;
}

unsigned char *pixels(size_t width, size_t height)
{
    size_t bytes = width * height * 4; /* 기대: SizeMath */
    return malloc(bytes);
}

int main(int argc, char **argv)
{
    unsigned char magic[4];

    forget();
    free(copy_text(argv[0]));
    puts(tag(argc));
    return read_magic(argv[0], magic) + first_field(argv[0]) + sum(&argc, 1) + open_port(NULL, 0) + (pixels(2, 2) == NULL);
}
