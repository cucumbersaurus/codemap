"""아직 잡지 못하는 것. 이 앱은 함수 하나 안의 흐름과 이름만 보고, 값의 타입이나 별칭은 따라가지 않는다."""
import re


def parse(text):
    found = re.match(r"(\d+)", text)
    pair = (found, text)
    return pair[0].group(1)  # 한계: NullDeref


def join(rows, sep):
    out = sep.join([])
    for r in rows:
        out += r  # 한계: Quadratic
    return out


def main():
    print(parse("1"), join([], ""))


main()
