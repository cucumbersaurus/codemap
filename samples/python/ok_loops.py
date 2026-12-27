"""bad_loops.py 의 문제를 고쳤거나, 비슷해 보이지만 괜찮은 코드"""
import math
from collections import deque

import numpy as np
import pandas as pd
from numba import njit


def smooth(values, width, sigma):
    kernel = np.exp(-np.arange(width) ** 2 / sigma)
    return np.convolve(values, kernel, mode="same")


def decay(rows):
    out = []
    for i, row in enumerate(rows):
        k = math.exp(-i)
        out.append(row * k)
    return out


def buckets(rows, n):
    out = []
    for r in rows:
        hist = np.zeros(n)
        hist[r] += 1
        out.append(hist)
    return np.stack(out)


def shrink(x, steps):
    for _ in range(steps):
        x = x - np.mean(x)
    return x


def table(files):
    parts = [pd.read_csv(f) for f in files]
    return pd.concat(parts)


def render(rows):
    parts = []
    for r in rows:
        parts.append("row " + str(r))
    return "".join(parts)


def walk(start, links):
    queue = deque([start])
    seen = {start}
    while queue:
        node = queue.popleft()
        for other in links[node]:
            if other not in seen:
                seen.add(other)
                queue.append(other)
    return seen


@njit
def energy(x):
    e = 0.0
    for i in range(len(x)):
        e += x[i] * x[i]
    return e


def small_choice(words):
    allowed = ["red", "green"]
    return [w for w in words if w in allowed]


def counts(words):
    n = 0
    for w in words:
        n += len(w)
    return n


def batches(x, size):
    out = []
    for i in range(0, len(x), size):
        out.append(x[i : i + size].sum())
    return out


def rotate(x, steps):
    for _ in range(steps):
        x = np.concatenate([x[1:], x[:1]])
    return x


def pack(rows):
    out = []
    for a, b in rows:
        graphic = np.stack([a["graphic"], b["graphic"]])
        out.append(graphic)
    return out


def unnormalize(n, d):
    # x_min = 0
    # x_max = d - 1
    # a = 2 / (d - 1)
    # b = -1
    # n = 2 / (d - 1) * x - 1
    # x = (n + 1) * (d - 1) / 2
    return (n + 1) / 2 * (d - 1)


def main():
    v = np.ones(4)
    print(smooth(v, 3, 1.0), decay(v), buckets([1], 3), shrink(v, 3), table([]), render([1]))
    print(walk(0, {0: []}), energy(v), small_choice(["a"]), counts(["a"]), batches(v, 2))
    print(rotate(v, 2), pack([]), unnormalize(1, 2))


main()
