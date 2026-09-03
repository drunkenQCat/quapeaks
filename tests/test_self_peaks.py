"""自研波形层（div=-ord('m')）的 Python 面契约。

测试自带一个最小层遍历器：目的正是**独立于 MAW 的解析器**来核对字节布局，
如果两边共用同一份读取代码，布局错位这类问题就检不出来了。
"""

import struct
import unittest

import quapeaks

DIV_SELF = -ord("m")
SR = 48000
# 1 s 方波（mono s16le）
PCM = b"".join(
    (12000 if (i // 40) % 2 == 0 else -12000).to_bytes(2, "little", signed=True)
    for i in range(SR * 2)
)
# MAW 自研管线的口径：1 kHz PCM、每 10 样本一峰 => 恰 100 峰/秒
SELF_SR = 1000
SELF_DIV = 10
SELF_PEAKS = bytes([1, 2, 3, 4, 5, 6, 7, 8])


def walk(buf: bytes):
    """解析全局头与 mipmap 表，返回 (magic, channels, count, table, data, sr)。"""
    magic = buf[0:4]
    channels, count = buf[4], buf[5]
    sample_rate, ts, size = struct.unpack_from("<iii", buf, 6)
    table = [struct.unpack_from("<ii", buf, 18 + 8 * i) for i in range(count)]
    data = buf[18 + 8 * count:]
    return magic, channels, count, table, data, sample_rate


def layer_width(div: int, channels: int, npeak: int) -> int:
    """各层数据段字节数；自研层用**自己**的公式，不吃容器头 channels。"""
    if div == DIV_SELF:
        return 8 + npeak * 2
    if div == -ord("s"):
        return channels * npeak * 4
    if div == -ord("r") or div == -ord("l"):
        return channels * npeak * 4
    return channels * npeak * 4


class SelfPeaksTests(unittest.TestCase):
    def _finish(self, flavor, peaks=SELF_PEAKS, sr=SELF_SR, div=SELF_DIV, inject=True):
        s = quapeaks.ReapeaksStreamer(
            SR, 1, features=["wave", "spectral", "loudness"], mipmap_levels=3, flavor=flavor
        )
        s.feed(PCM)
        if inject:
            s.set_self_peaks(sr, div, peaks)
        return s.finish(1700000000, 1234)

    def test_layer_is_appended_with_own_token(self):
        out = self._finish("quapeaks")
        magic, channels, count, table, data, _ = walk(out)
        self.assertEqual(magic, b"QPK1")
        self.assertEqual(table[-1], (DIV_SELF, 4), "4 对 i8 峰 => npeak=4")
        self.assertNotIn(DIV_SELF, [d for d, _ in table[:-1]], "token 不得与既有层重复")

    def test_all_layers_walk_without_gap(self):
        # 每层按各自公式推进，最后必须正好吃掉数据段——偏移错了这里就会剩/缺字节
        out = self._finish("quapeaks")
        _, channels, count, table, data, _ = walk(out)
        off = 0
        for div, npeak in table:
            off += layer_width(div, channels, npeak)
        self.assertEqual(off, len(data), "层宽公式与文件实际数据长度不符 → 布局或偏移有误")

    def test_self_section_carries_exact_rate_not_rounded_pps(self):
        out = self._finish("quapeaks")
        _, channels, count, table, data, _ = walk(out)
        off = 0
        for div, npeak in table:
            w = layer_width(div, channels, npeak)
            if div == DIV_SELF:
                section = data[off:off + w]
                break
            off += w
        else:
            self.fail("未找到自研层")
        sr, div = struct.unpack_from("<II", section, 0)
        self.assertEqual((sr, div), (SELF_SR, SELF_DIV))
        self.assertEqual(section[8:], SELF_PEAKS)
        # 刻度必须由 (sample_rate, division) 还原，不能被取整
        self.assertEqual(sr / div, 100.0)

    def test_reaper_flavor_rejects_self_peaks(self):
        # RPKN 里塞 REAPER 不认的层 = 谎报格式，必须抛错而非静默写入
        with self.assertRaises(ValueError) as ctx:
            self._finish("reapeaks")
        self.assertIn("quapeaks", str(ctx.exception))

    def test_reaper_output_is_byte_identical_without_self_layer(self):
        a = self._finish("reapeaks", inject=False)
        self.assertEqual(a[:4], b"RPKN", "兼容模式 magic 不得被本特性影响")
        _, _, count, table, _, _ = walk(a)
        self.assertEqual([d for d, _ in table][:3], [160, 2400, 48000])
        self.assertNotIn(DIV_SELF, [d for d, _ in table])

    def test_rejects_malformed_peaks(self):
        for bad_kwargs in (
            {"peaks": b"", "sr": 1000, "div": 10},
            {"peaks": b"\x01\x02\x03", "sr": 1000, "div": 10},
            {"peaks": b"\x01\x02", "sr": 1000, "div": 0},
            {"peaks": b"\x01\x02", "sr": 0, "div": 10},
        ):
            with self.assertRaises(ValueError, msg=str(bad_kwargs)):
                self._finish("quapeaks", **bad_kwargs)


if __name__ == "__main__":
    unittest.main()
