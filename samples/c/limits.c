/* 아직 잡지 못하는 것. 함수를 넘나드는 해제와 다른 이름으로 가리키는 메모리는 따라가지 않는다. */
#include <stdio.h>
#include <stdlib.h>

struct job {
    int id;
};

static void finish(struct job *j)
{
    free(j);
}

static int after_finish(struct job *j)
{
    finish(j);
    return j->id; /* 한계: Lifetime */
}

static int alias(void)
{
    int *p = malloc(sizeof(*p));
    int *q;

    if (!p)
        return 0;
    *p = 3;
    q = p;
    free(p);
    return *q; /* 한계: Lifetime */
}

int main(void)
{
    struct job *j = calloc(1, sizeof(*j));

    if (!j)
        return 1;
    return after_finish(j) + alias();
}
