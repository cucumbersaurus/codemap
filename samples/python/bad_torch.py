"""GPU 를 놀리는 PyTorch 코드"""
import torch
from torch.utils.data import DataLoader


def train(model, data, opt, loss_fn):
    loader = DataLoader(data, batch_size=32)  # 기대: GpuHabit
    total = 0
    for x, y in loader:
        noise = torch.randn(x.shape).cuda()  # 기대: GpuHabit
        loss = loss_fn(model(x.cuda() + noise), y.cuda())
        loss.backward()
        opt.step()
        total += loss  # 기대: GpuHabit
        torch.cuda.empty_cache()  # 기대: GpuHabit
    return total


def evaluate(model, loader):
    model.eval()  # 기대: GpuHabit
    hits = 0
    for x, y in loader:
        hits += (model(x.cuda()).argmax(1) == y.cuda()).sum().item()
    return hits


def gather(batches):
    out = torch.zeros(0)
    for b in batches:
        out = torch.cat([out, b])  # 기대: Quadratic
    return out


if __name__ == "__main__":
    train(None, [], None, None)
    evaluate(None, [])
    gather([])
