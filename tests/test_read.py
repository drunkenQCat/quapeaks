"""Differential tests against the MAW layer semantics, without MAW or NumPy."""

import math
import random
import struct
import unittest

import quapeaks


class LayerTests(unittest.TestCase):
    def test_all_i16_codes(self):
        # Both half-way cases (+/-16384) must round to the even +/-64.
        codes = range(-32768, 32768)
        raw = b"".join(struct.pack("<hh", x, x) for x in codes)
        expected = bytes(round(x * 127 / 32768) & 255 for x in codes for _ in range(2))
        self.assertEqual(quapeaks.wave_peak_bytes(raw, 1), expected)

    def test_cross_channel_extrema(self):
        rng = random.Random(42)
        for channels in (1, 2, 3, 6, 255):
            raw = rng.randbytes(channels * 4 * 123)
            expected = bytearray()
            for row in struct.iter_unpack("<" + "hh" * channels, raw):
                for x in (min(row[1::2]), max(row[::2])):
                    expected.append(round(x * 127 / 32768) & 255)
            self.assertEqual(quapeaks.wave_peak_bytes(raw, channels), expected)

    def test_generated_wave_layers(self):
        pcm = struct.pack("<hhhh", 123, -10000, 30000, -32768)
        for flavor, magic in (("quapeaks", b"QPK1"), ("reapeaks", b"RPKN")):
            data = quapeaks.generate(pcm, 48000, 2, divs=[2], flavor=flavor)
            self.assertEqual(data[:4], magic)
            self.assertEqual(
                quapeaks.wave_peak_bytes(data[26:], 2), struct.pack("bb", -127, 116)
            )

    def test_loudness(self):
        rng = random.Random(33)
        for channels in (1, 2, 6, 255):
            for n in (1, 19, 20, 21, 103):
                raw = b"".join(
                    struct.pack(
                        "<f",
                        rng.choice(
                            (math.inf, -math.inf, math.nan, rng.uniform(-2, 2), 0.5)
                        ),
                    )
                    for _ in range(n * channels)
                )
                values = []
                for row in struct.iter_unpack("<" + "f" * channels, raw):
                    finite = [x for x in row if math.isfinite(x)]
                    if finite:
                        values.append(max(finite))
                stats = quapeaks.loudness_stats(raw, channels)
                if not values:
                    self.assertIsNone(stats)
                    continue
                count, peak, mean, rms, p95 = stats
                self.assertEqual(count, len(values))
                self.assertEqual(peak, max(values))
                self.assertEqual(p95, sorted(values)[math.ceil(count * 0.95) - 1])
                self.assertAlmostEqual(mean, sum(values) / count, places=12)
                self.assertAlmostEqual(
                    rms, math.sqrt(sum(x * x for x in values) / count), places=12
                )

    def test_rank_and_extremes(self):
        raw = struct.pack("<20f", *range(20))
        self.assertEqual(quapeaks.loudness_stats(raw, 1)[-1], 18)
        self.assertEqual(quapeaks.loudness_stats(raw, 1, percentile=0.5)[-1], 9)
        self.assertEqual(quapeaks.loudness_stats(raw, 1, 1)[-1], 19)
        self.assertEqual(quapeaks.loudness_stats(raw, 1, 0.001)[-1], 0)
        raw = struct.pack("<4f", math.inf, -3, math.nan, -math.inf)
        self.assertEqual(quapeaks.loudness_stats(raw, 2), (1, -3, -3, 3, -3))
        self.assertIsNone(quapeaks.loudness_stats(raw[8:], 2))
        extreme = struct.pack("<f", 3.4e38)
        self.assertTrue(math.isfinite(quapeaks.loudness_stats(extreme, 1)[3]))

    def test_mean_with_cancellation(self):
        raw = struct.pack("<3f", 1e30, 1, -1e30)
        self.assertEqual(quapeaks.loudness_stats(raw, 1)[2], 1 / 3)

    def test_empty_and_invalid(self):
        self.assertEqual(quapeaks.wave_peak_bytes(b"", 2), b"")
        self.assertIsNone(quapeaks.loudness_stats(b"", 2))
        for fn in (quapeaks.wave_peak_bytes, quapeaks.loudness_stats):
            for channels in (-(2**31) - 1, 2**31):
                with self.assertRaises(OverflowError):
                    fn(b"", channels)
            for channels in (-(2**31), -1, 0, 256, 2**31 - 1):
                with self.assertRaises(ValueError):
                    fn(b"", channels)
            for size in (1, 2, 4, 7, 9):
                with self.assertRaises(ValueError):
                    fn(bytes(size), 2)
            with self.assertRaises(TypeError):
                fn("not bytes", 1)
        for p in (0, -1, 1.1, math.nan, math.inf):
            with self.assertRaises(ValueError):
                quapeaks.loudness_stats(b"", 2, p)
