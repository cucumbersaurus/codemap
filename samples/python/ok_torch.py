"""bad_torch.py 의 문제를 고친 코드"""
import torch
from torch.utils.data import DataLoader


def train(model, data, opt, loss_fn, device):
    loader = DataLoader(data, batch_size=32, num_workers=4, pin_memory=True)
    total = torch.zeros((), device=device)
    for x, y in loader:
        x = x.to(device, non_blocking=True)
        noise = torch.randn(x.shape, device=device)
        loss = loss_fn(model(x + noise), y.to(device, non_blocking=True))
        loss.backward()
        opt.step()
        total += loss.detach()
    return total.item()


@torch.no_grad()
def evaluate(model, loader, device):
    model.eval()
    hits = 0
    for x, y in loader:
        hits += (model(x.to(device)).argmax(1) == y.to(device)).sum().item()
    return hits


def gather(batches):
    out = []
    for b in batches:
        out.append(b)
    return torch.cat(out)


if __name__ == "__main__":
    train(None, [], None, None, "cuda")
    evaluate(None, [], "cuda")
    gather([])
