"""같은 갈래가 여러 함수에 흩어진 코드"""


def area(shape):
    if shape.kind == "circle":  # 기대: RepeatedSwitch
        return 3 * shape.r * shape.r
    elif shape.kind == "square":
        return shape.w * shape.w
    elif shape.kind == "rect":
        return shape.w * shape.h
    return 0


def label(shape):
    if shape.kind == "circle":  # 기대: RepeatedSwitch
        return "동그라미"
    elif shape.kind == "square":
        return "정사각형"
    elif shape.kind == "rect":
        return "직사각형"
    return ""


def corners(shape):
    if shape.kind == "circle":  # 기대: RepeatedSwitch
        return 0
    elif shape.kind == "square":
        return 4
    elif shape.kind == "rect":
        return 4
    return -1
