"""반복문 안에 두면 느린 것들"""
import math
import re

import numpy as np
import pandas as pd


def smooth(values, width, sigma):
    out = np.zeros(len(values))
    for i in range(len(values)):
        kernel = np.exp(-np.arange(width) ** 2 / sigma)  # 기대: LoopWaste
        out[i] = np.dot(kernel, values[i])
    return out


def scale(rows, factor):
    done = []
    for row in rows:
        k = math.sqrt(factor)  # 기대: LoopWaste
        done.append(row * k)
    return done


def ranks(items, scores):
    out = []
    for s in items:
        order = sorted(scores)  # 기대: LoopWaste
        out.append(order.index(s))
    return out


class Grid:
    def fill(self, out, h, w):
        for y in range(h):
            for x in range(w):
                out.append(x * self.cfg.dx + self.cfg.dx * self.cfg.dx)  # 기대: LoopWaste


def collect(chunks):
    total = np.array([])
    for c in chunks:
        total = np.append(total, c)  # 기대: Quadratic
    return total


def table(files):
    df = pd.DataFrame()
    for f in files:
        df = pd.concat([df, pd.read_csv(f)])  # 기대: Quadratic
    return df


def render(rows):
    text = ""
    for r in rows:
        text += "row " + str(r)  # 기대: Quadratic
    return text


def walk(start, links):
    queue = [start]
    seen = []
    while queue:
        node = queue.pop(0)  # 기대: Quadratic
        if node in seen:  # 기대: Quadratic
            continue
        seen.append(node)
        queue.extend(links[node])
    return seen


def energy(n):
    x = np.random.rand(n)
    e = 0.0
    for i in range(n):
        e += x[i] * x[i]  # 기대: PyScalar
    return e


def prices(df):
    out = []
    for _, row in df.iterrows():  # 기대: PyScalar
        out.append(row["a"] * row["b"])
    df["c"] = df.apply(lambda r: r["a"] + r["b"], axis=1)  # 기대: PyScalar
    return out


def scrub(lines):
    out = []
    for line in lines:
        secret = re.compile(r"token=\w+")  # 기대: LoopWaste
        out.append(secret.sub("", line))
    return out


def clip(n):
    w = np.random.rand(n)
    for i in range(len(w)):
        w[i] = min(w[i], 0.5)  # 기대: PyScalar
    return w


for a in range(1000):  # 기대: LoopWaste
    for b in range(1000):
        if a * b == 777:
            print(a, b)


def main():
    v = np.ones(4)
    print(smooth(v, 3, 1.0), scale(v, 2), ranks([1], [1]), collect([v]), table([]), render([1]))
    print(walk(0, {0: []}), energy(3), prices(pd.DataFrame()), re.sub("a", "b", "c"))
    clip(3)
    scrub([])
    Grid().fill([], 2, 2)


main()
