"""죽거나, 섞이거나, 뚫리는 파이썬 코드"""
import hashlib
import os
import random
import re
import subprocess
import tarfile
import threading
import time
from os.path import *  # 기대: WildImport

import requests
from flask import Flask, request, send_file

app = Flask(__name__)
API_TOKEN = "q8Zt3vLx0PfRw7KdYb2N"  # 기대: HardSecret
lock_a = threading.Lock()
lock_b = threading.Lock()


def version(text):
    m = re.search(r"v(\d+)", text)
    return m.group(1)  # 기대: NullDeref


def find_user(users, name):
    for u in users:
        if u.name == name:
            return u
    return None


def email(users, name):
    user = find_user(users, name)
    return user.email  # 기대: NullDeref


def port():
    return os.environ.get("PORT").strip()  # 기대: NullDeref


def add(item, bucket=[]):  # 기대: SharedDefault
    bucket.append(item)
    return bucket


def handlers(names):
    out = []
    for n in names:
        out.append(lambda: print(n))  # 기대: SharedDefault
    return out


def clean(items):
    for x in items:
        if x < 0:
            items.remove(x)  # 기대: LoopMutation


def check(kind, ratio):
    if kind is "fast":  # 기대: OddCondition
        return 1
    if ratio == 0.1:  # 기대: OddCondition
        return 2
    assert (ratio > 0, "비율은 양수")  # 기대: OddCondition
    return 3


def build():
    subprocess.run(["make", "all"])  # 기대: IgnoredResult


def new_token():
    token = "".join(random.choice("abc") for _ in range(8))  # 기대: WeakSecurity
    return token


def hash_password(password):
    return hashlib.md5(password.encode()).hexdigest()  # 기대: WeakSecurity


def fetch(url):
    return requests.get(url, verify=False)  # 기대: WeakSecurity


def unpack(path):
    with tarfile.open(path) as t:
        t.extractall("out")  # 기대: WebTaint


@app.route("/file")
def download():
    name = request.args["name"]
    return send_file("data/" + name)  # 기대: WebTaint


@app.route("/hello/<who>")
def hello(who):
    return "<h1>" + who + "</h1>"  # 기대: WebTaint


@app.route("/proxy")
def proxy():
    return requests.get(request.args["url"]).text  # 기대: WebTaint


def one():
    with lock_a:
        with lock_b:  # 기대: LockOrder
            return 1


def two():
    with lock_b:
        with lock_a:  # 기대: LockOrder
            return 2


def wait():
    with lock_a:
        time.sleep(3)  # 기대: LockHeld


def main():
    print(version("v1"), email([], "a"), port(), add(1), handlers(["a"]), check("a", 1), new_token())
    print(hash_password("a"), fetch("u"), one(), two(), exists("a"), API_TOKEN)
    clean([1])
    build()
    unpack("a")
    wait()


main()
