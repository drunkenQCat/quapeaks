"""两种容器方言（flavor）的契约。

重点不是「能不能换 magic」，而是**换方言不得夹带任何其他改动**，以及
REAPER 兼容模式必须仍然长得像 REAPER —— 后者用真机 fixture 的 magic 当独立
锚点校验，而不是拿本包自己的输出跟自己比。
"""

import unittest
from pathlib import Path

import quapeaks

TEST_DATA_DIR = Path(__file__).resolve().parent / "test_data"

# 48 kHz 单声道 1 s 的方波，够触发三层 mipmap 与 spectral。
SR = 48000
PCM = bytes().join(
    [b"\x00\x80" if (i // 40) % 2 == 0 else b"\x00\x7f" for i in range(SR * 2)]
)


def _gen(flavor=None):
    kwargs = {} if flavor is None else {"flavor": flavor}
    return quapeaks.generate(
        PCM,
        SR,
        1,
        features=["wave", "spectral", "loudness"],
        mipmap_levels=3,
        src_timestamp=1700000000,
        src_filesize=1234,
        **kwargs,
    )


class FlavorTests(unittest.TestCase):
    def test_default_flavor_is_reaper_compatible(self):
        out = _gen()
        self.assertEqual(out[:4], b"RPKN", "缺省方言必须保持 RPKN（改名前的历史行为）")
        self.assertEqual(_gen("reapeaks"), out, "显式 'reapeaks' 必须等于缺省")

    def test_native_flavor_only_changes_magic(self):
        reaper = _gen("reapeaks")
        native = _gen("quapeaks")
        self.assertEqual(len(native), len(reaper), "换方言不得改变产物长度")
        self.assertEqual(native[4:], reaper[4:], "除 magic 外必须逐字节相同")
        self.assertEqual(native[:3], b"QPK")
        self.assertTrue(
            chr(native[3]).isprintable() and native[3] != 0x20,
            f"版本位应为可打印 ASCII，收到 {native[3]!r}",
        )

    def test_streamer_honors_flavor(self):
        streamer = quapeaks.ReapeaksStreamer(
            SR,
            1,
            features=["wave", "spectral", "loudness"],
            mipmap_levels=3,
            flavor="quapeaks",
        )
        streamer.feed(PCM)
        out = streamer.finish(1700000000, 1234)
        self.assertEqual(out[:3], b"QPK")
        self.assertEqual(out[:4], _gen("quapeaks")[:4])

    def test_unknown_flavor_rejected(self):
        for bad in ["moypeaks", "reapeaks-rs", "RPKN", "REAPER", ""]:
            with self.assertRaises(ValueError, msg=bad):
                _gen(bad)

    @unittest.skipUnless(
        (TEST_DATA_DIR / "tone30.wav.ReaPeaks").exists(),
        "REAPER 真机 fixture 缺失",
    )
    def test_compat_mode_matches_reaper_fixture_shape(self):
        # 独立锚点：真机 REAPER 文件的 magic 必须与本包缺省/兼容产物一致。
        fixture = (TEST_DATA_DIR / "tone30.wav.ReaPeaks").read_bytes()
        self.assertEqual(fixture[:4], b"RPKN")
        self.assertEqual(_gen()[:4], fixture[:4], "兼容模式必须吐 REAPER 实际使用的 magic")
        self.assertEqual(_gen("quapeaks")[:4], b"QPK1", "自有方言必须与 REAPER 的 magic 区分开")
        # 全局头其余字段布局相同：channels/mipmap_count 在 4-5 字节，
        # sample_rate 在 6-9 字节小端。
        self.assertEqual(len(_gen()[:18]), 18)
        self.assertEqual(int.from_bytes(_gen()[6:10], "little"), 48000)


if __name__ == "__main__":
    unittest.main()
