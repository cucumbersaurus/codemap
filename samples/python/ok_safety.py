"""bad_safety.py 와 비슷하지만 괜찮은 코드"""
import hashlib
import os
import random
import re
import secrets
import subprocess
import tarfile
import threading
from html import escape

import requests
from flask import Flask, abort, render_template, request, send_file

app = Flask(__name__)
API_TOKEN = os.environ.get("API_TOKEN", "")
PASSWORD_FIELD = "password"
lock_a = threading.Lock()
lock_b = threading.Lock()


def version(text):
    m = re.search(r"v(\d+)", text)
    if m is None:
        return None
    return m.group(1)


def major(text):
    if (m := re.match(r"(\d+)", text)) and m.group(1) != "0":
        return m.group(1)
    return "0"


def names(lines):
    out = []
    for line in lines:
        m = re.match(r"(\w+)", line)
        if not m:
            continue
        out.append(m.group(1))
    return out


def find_user(users, name):
    for u in users:
        if u.name == name:
            return u
    return None


def email(users, name):
    user = find_user(users, name)
    return user.email if user else ""


def port():
    return os.environ.get("PORT", "80").strip()


def add(item, bucket=None):
    bucket = [] if bucket is None else bucket
    bucket.append(item)
    return bucket


def total(values, weights=[1, 2]):
    return sum(v * w for v, w in zip(values, weights))


def ordered(names):
    out = []
    for n in names:
        out.append(sorted(n, key=lambda c: (c != n[0], c)))
    return out


def clean(items):
    for x in list(items):
        if x < 0:
            items.remove(x)


def drop_one(items, bad):
    for x in items:
        if x == bad:
            items.remove(x)
            break


def check(kind, ratio):
    if kind == "fast":
        return 1
    if ratio == 0.0 or ratio is None:
        return 2
    assert ratio > 0, "비율은 양수"
    return 3


def build():
    subprocess.run(["make", "all"], check=True)
    done = subprocess.run(["ls"])
    return done.returncode


def roll():
    return random.choice([1, 2, 3])


def new_token():
    return secrets.token_hex(16)


def fingerprint(data):
    return hashlib.md5(data).hexdigest()


def fetch(url):
    return requests.get(url, timeout=3)


def unpack(path):
    with tarfile.open(path) as t:
        t.extractall("out", filter="data")


@app.route("/file/<int:number>")
def download(number):
    return send_file(f"data/{int(number)}.txt")


@app.route("/theme")
def theme():
    name = request.args["name"]
    if name not in ("dark", "light"):
        abort(404)
    return send_file("themes/" + name)


@app.route("/hello/<who>")
def hello(who):
    return "<h1>" + escape(who) + "</h1>"


@app.route("/page")
def page():
    return render_template("page.html", q=request.args["q"])


def known(x):
    # NaN 이면 자기 자신과도 다르다
    return x == x and x > 0


def label(ctx):
    return ctx.find("a").text if ctx.find("a") else ""


def trim(groups):
    for g in groups:
        del groups[g][0]


_seen = {}


def lookup(key, _cache={}):
    _cache[key] = _cache.get(key, 0) + 1
    return _cache[key]


def one():
    with lock_a:
        with lock_b:
            return 1


def two():
    with lock_a:
        with lock_b:
            return 2


def main():
    print(version("v1"), major("1"), names([]), email([], "a"), port(), add(1), total([1]), ordered(["a"]), check("a", 1))
    print(build(), roll(), new_token(), fingerprint(b"a"), fetch("u"), one(), two(), API_TOKEN, PASSWORD_FIELD)
    clean([1])
    drop_one([1], 1)
    trim({})
    print(known(1.0), label(app), lookup(1), _seen)
    unpack("a")


main()
