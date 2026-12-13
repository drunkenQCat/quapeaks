"""公共 API 面契约。

L1（cargo 单元向量）/ L2（差分）/ L3（REAPER 真机 fixture）都只验生成字节，
不验 Python 面的名字。reapeaks 0.1.0 那次正是「PyPI 发行名改了、wheel 里的
模块名没改」导致 import 永远失败却无人察觉。本文件补上这层：包必须叫
quapeaks、可导入、公共符号齐全、文件命名策略常量符合约定。
"""

import unittest

import quapeaks


class PublicSurfaceTests(unittest.TestCase):
    def test_module_is_named_quapeaks(self):
        self.assertEqual(quapeaks.__name__, "quapeaks")
        path = quapeaks.__file__.replace("\\", "/")
        self.assertTrue(path.endswith("quapeaks/__init__.py"), path)

    def test_native_extension_lives_under_quapeaks(self):
        self.assertIn("quapeaks._native", str(quapeaks.ReapeaksStreamer.__module__))

    def test_public_symbols(self):
        self.assertEqual(
            sorted(quapeaks.__all__),
            [
                "FILE_SUFFIX", "REAPER_SUFFIXES", "ReapeaksStreamer",
                "generate", "loudness_stats", "wave_peak_bytes",
            ],
        )
        self.assertTrue(callable(quapeaks.generate))
        self.assertTrue(callable(quapeaks.ReapeaksStreamer))

    def test_file_suffix_is_lowercase_dotted_and_ours(self):
        suffix = quapeaks.FILE_SUFFIX
        self.assertTrue(suffix.startswith("."), suffix)
        self.assertEqual(suffix, ".quapeaks")
        self.assertEqual(suffix, suffix.lower(), "后缀须全小写，避开 Linux 大小写陷阱")
        self.assertNotIn(suffix, quapeaks.REAPER_SUFFIXES, "不得占用 REAPER 自有后缀")

    def test_reaper_suffixes_kept_for_read_compatibility(self):
        # 本包产物写 .quapeaks，但 REAPER 自己生成的 .ReaPeaks 必须仍可被识别，
        # 否则既有用户媒体旁的缓存会变瞎。
        self.assertEqual(
            quapeaks.REAPER_SUFFIXES, (".ReaPeaks", ".reapeaks", ".REAPEAKS")
        )

    def test_native_binary_is_not_the_old_module(self):
        # 环境无关的等价检查：真正加载的二进制必须叫 _native 且路径在
        # quapeaks/ 包内，不含 reapeaks —— 这才是 0.1.0 事故的直接指纹。
        from quapeaks import _native

        origin = _native.__file__.replace("\\", "/")
        self.assertIn("/quapeaks/", origin)
        self.assertNotIn("reapeaks", origin.lower())
        self.assertTrue(origin.endswith("_native.pyd") or origin.endswith("_native.so")
                        or origin.endswith("_native.dylib"), origin)


if __name__ == "__main__":
    unittest.main()
