"""주석으로 남은 옛 코드"""
import pump
import shapes


def invoice(use, rate):
    # 기대: DeadComment
    # total = 0
    # for u in use:
    #     total += u.amount * rate
    #     if total > limit:
    #         break
    # return total
    days = use.seconds / 86400  # 기대: MagicNumber
    return days * rate * pump.flow(use.level) + shapes.corners(use) + len(shapes.label(use)) + pump.daily(1)


print(invoice(None, 1))
