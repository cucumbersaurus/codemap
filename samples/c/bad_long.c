/* 리눅스 코딩 스타일의 세 기준을 모두 넘는 함수 */
#include <stdio.h>

int settle(const int *in, int n, int *out) /* 기대: FnShape */
{
    int low = 0;
    int high = 0;
    int mid = 0;
    int left = 0;
    int right = 0;
    int kept = 0;
    int lost = 0;
    int moved = 0;
    int same = 0;
    int first = 0;
    int last = 0;
    int spare = 0;

    for (int i = 0; i < n; i++) {
        low += in[i];
        if (in[i] > 0) {
            high += in[i];
            for (int k = 0; k < i; k++) {
                if (out[k] == in[i]) {
                    same += 1;
                    kept += out[k];
                }
            }
        }
        left = right;
        right = in[i];
    }
    mid = low / 2 + high / 2;
    printf("%d\n", mid);
    printf("%d\n", left);
    printf("%d\n", right);
    lost = low - kept;
    moved = high - kept;
    first = n > 0;
    last = n > 1;
    spare = first + last;
    printf("%d\n", lost);
    printf("%d\n", moved);
    printf("%d\n", same);
    printf("%d\n", spare);
    out[0] = lost;
    printf("%d\n", first);
    printf("%d\n", last);
    printf("%d\n", kept);
    printf("%d\n", low);
    printf("%d\n", high);
    return mid + lost + moved + spare;
}

int main(void)
{
    int in[4] = {1, 2, 3, 4};
    int out[4] = {0};

    return settle(in, 4, out);
}
