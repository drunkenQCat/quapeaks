"""Reproducible stereo layer benchmark. Requires the installed release wheel."""

import argparse
import math
import platform
import random
import statistics
import struct
import time

import quapeaks


def python_layers(wave, loud, table):
    out = bytearray(len(wave) // 4)
    for i, (h1, l1, h2, l2) in enumerate(struct.iter_unpack("<hhhh", wave)):
        out[2 * i] = table[l1 if l1 < l2 else l2]
        out[2 * i + 1] = table[h1 if h1 > h2 else h2]
    bins = []
    for row in struct.iter_unpack("<ff", loud):
        finite = [v for v in row if math.isfinite(v)]
        if finite:
            bins.append(max(finite))
    n = len(bins)
    ordered = sorted(bins)
    return bytes(out), (
        n,
        ordered[-1],
        sum(bins) / n,
        math.sqrt(sum(v * v for v in bins) / n),
        ordered[math.ceil(0.95 * n) - 1],
    )


def measure(seconds, rounds):
    rng = random.Random(42)
    # Two int16 (high, low) pairs per row, 300 rows/s. Arbitrary pair order
    # deliberately exercises the whole i16 domain, including DC-like rows.
    wave = rng.randbytes(seconds * 300 * 8)
    loud = b"".join(
        struct.pack("<ff", rng.random(), rng.random()) for _ in range(seconds * 40)
    )
    table = bytes(round(x * 127 / 32768) & 255 for x in range(-32768, 32768))
    table = table[32768:] + table[:32768]  # signed indexing
    methods = {
        "Python": lambda: python_layers(wave, loud, table),
        "PyO3": lambda: (
            quapeaks.wave_peak_bytes(wave, 2),
            quapeaks.loudness_stats(loud, 2),
        ),
    }
    expected, stats = methods["Python"]()
    actual, got = methods["PyO3"]()
    assert expected == actual and stats[:2] == got[:2] and stats[-1] == got[-1]
    assert all(math.isclose(a, b, rel_tol=1e-12) for a, b in zip(stats, got))
    samples = {name: [] for name in methods}
    for i in range(rounds):
        for name in reversed(methods) if i % 2 else methods:
            start = time.perf_counter()
            result = methods[name]()
            samples[name].append((time.perf_counter() - start) * 1000)
            del result
    for name, times in samples.items():
        p95 = sorted(times)[math.ceil(0.95 * rounds) - 1]
        print(
            f"{seconds}s {name}: median {statistics.median(times):.2f} ms, p95 {p95:.2f} ms"
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seconds", nargs="+", type=int, default=[60, 4920])
    parser.add_argument("--rounds", type=int, default=10)
    args = parser.parse_args()
    if min(args.seconds) < 1 or args.rounds < 1:
        parser.error("seconds and rounds must be positive")
    print(
        platform.system(),
        platform.machine(),
        platform.python_version(),
        args.rounds,
        "rounds",
    )
    for duration in args.seconds:
        measure(duration, args.rounds)
