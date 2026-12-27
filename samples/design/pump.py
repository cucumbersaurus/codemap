"""뜻을 적지 않은 숫자"""
import shapes


def flow(level):
    return level * 86400 / shapes.area(level)  # 기대: MagicNumber


def daily(total):
    # TODO: 윤초. 기대: DebtNote
    # FIXME: 음수가 들어오면 거꾸로 돈다. 기대: DebtNote
    return total / 86400  # 기대: MagicNumber
