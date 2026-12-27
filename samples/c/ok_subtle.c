/* bad_subtle.c 와 닮았지만 괜찮은 코드 */
#include <stdint.h>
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
    if (fread(out, 1, 4, f) != 4) {
        fclose(f);
        return -1;
    }
    fclose(f);
    return 0;
}

int first_field(const char *line)
{
    char *work = malloc(64);
    if (work == NULL)
        return -1;
    snprintf(work, 64, "%s", line);
    int note = work[0] == '#';
    free(work);
    return !note;
}

char *copy_text(const char *src)
{
    size_t n = strlen(src) + 1;
    char *dst = malloc(n);
    if (!dst)
        return NULL;
    memcpy(dst, src, n);
    return dst;
}

char *tag(int kind, char *out, size_t cap)
{
    char *p = out;
    snprintf(p, cap, "t%d", kind);
    return p;
}

/* 첫 바퀴를 따로 다루므로 prev 는 넣은 뒤에만 읽는다 */
int rises(const int *v, int n)
{
    int prev, up = 0;
    for (int i = 0; i < n; i++) {
        if (i > 0)
            up += v[i] > prev;
        prev = v[i];
    }
    return up;
}

void forget(void)
{
    for (int i = 0; i < 32; i++)
        recent[i] = 0;
}

int open_port(const struct sockaddr *addr, socklen_t len)
{
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    if (fd < 0)
        return -1;
    if (bind(fd, addr, len) < 0 || listen(fd, 16) < 0) {
        close(fd);
        return -1;
    }
    return fd;
}

unsigned char *pixels(size_t width, size_t height)
{
    if (height == 0 || width > SIZE_MAX / 4 / height)
        return NULL;
    size_t bytes = width * height * 4;
    return malloc(bytes);
}

int main(int argc, char **argv)
{
    unsigned char magic[4];
    char text[16];

    forget();
    free(copy_text(argv[0]));
    puts(tag(argc, text, sizeof(text)));
    return read_magic(argv[0], magic) + first_field(argv[0]) + rises(&argc, 1) + open_port(NULL, 0) + (pixels(2, 2) == NULL);
}
