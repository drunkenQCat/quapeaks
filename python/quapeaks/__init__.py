"""REAPER .ReaPeaks（RPKN v1.1）流式生成器。

公共 API 由 Rust 实现（``quapeaks._native``），本包只做再导出。
文件命名策略（``FILE_SUFFIX`` / ``REAPER_SUFFIXES``）由本包定义 —— Rust 内核只做
纯计算，既不决定文件名也不落盘。
类型桩 ``_native.pyi`` 由 ``cargo run --bin stub_gen --features py``
生成（构建产物，不入 Git）。
"""

from ._native import ReapeaksStreamer, generate, loudness_stats, wave_peak_bytes

# 本包产物的规范文件名后缀。
#
# 内容仍是 REAPER 兼容的 RPKN 字节，但不再占用 REAPER 自有的 .ReaPeaks 名字：
# REAPER 只按 <源媒体>.ReaPeaks 寻找缓存，因此本包产物对 REAPER 不可见，
# 换来在同一容器里携带自研层的自由。取全小写是为 Linux 大小写敏感安全。
FILE_SUFFIX = ".quapeaks"

# REAPER 自有的后缀，仅供读取兼容（调用方应按大小写不敏感匹配）。
REAPER_SUFFIXES = (".ReaPeaks", ".reapeaks", ".REAPEAKS")

__all__ = [
    "FILE_SUFFIX",
    "REAPER_SUFFIXES",
    "ReapeaksStreamer",
    "generate",
    "loudness_stats",
    "wave_peak_bytes",
]