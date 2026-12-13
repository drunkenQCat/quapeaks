# quapeaks

REAPER `.ReaPeaks`（RPKN v1.1）流式生成器：Rust 内核 + PyO3 绑定。发行名与 Python 模块名统一为 `quapeaks`。

仓库：[https://github.com/drunkenQCat/quapeaks](https://github.com/drunkenQCat/quapeaks)

本仓由 [drunkenQCat/reapeaks-rs](https://github.com/drunkenQCat/reapeaks-rs) 改名而来，保留全量提交历史与标签；`v0.1.0`–`v0.3.1` 及更早标签属前身时代，对应 PyPI 发行名 `reapeaks`。

## 这是什么

REAPER 在首次导入媒体时生成 `.ReaPeaks` 峰值文件，用于波形 / 频谱 / 响度的快速显示与读取。本项目把这一生成内核用 Rust 重写，经 PyO3 暴露为与现有 Python 调用近乎同构的接口：把逐峰值的解释器循环替换为原生循环 + 多核并行，显著降低长时间媒体的峰值生成耗时。

输入是已解码的 s16le 交错 PCM 字节，输出是完整的 RPKN 字节；ffmpeg 子进程管理仍留在上游（如 MAW 的 `reapeaks.py`），本包只做纯计算内核。

## 特性

- **流式接口**：`ReapeaksStreamer.feed(bytes)` / `finish()`，任意分块、内存有界，可无缝接 ffmpeg 管道。
- **bulk 入口**：`generate(pcm, ...)` 一次性传入整段 PCM，内部全量并行，最快路径。
- **三种 mipmap**：`wave`（默认）/ `spectral` / `loudness`，用 `features` 开关选择任意子集。
- **层数开关**：`mipmap_levels` 保留最细的 N 层（默认 1）。
- **自定义分层**：`divs` 自定义 division factors；默认约 300 / 20 / 1 峰值每秒。
- **分块不变性**：任意分块 `feed` 与一次喂完，输出逐字节一致。
- **精度契约**：wave 层与 Python 参考实现逐字节一致；spectral ±1 容差；loudness 1 ulp 容差。
- **abi3 wheel**：单份 wheel 覆盖多个 Python 版本（requires-python ≥ 3.10）。
- **容器方言**：`flavor="reapeaks"` 吐 `RPKN`，与 REAPER 真机产物逐字节一致（这是格式正确性的独立基准，缺省即此）；`flavor="quapeaks"` 同布局但吐 `QPK`+版本位，允许携带 REAPER 不认的自研层。
- **自研波形层**：`set_self_peaks(sample_rate, division, peaks)` 可把上游算好的单声道 int8 min/max 峰作为 `div = -(int)'m'` 层追加到容器末尾（仅 `flavor="quapeaks"` 可用）。层自带 `(sample_rate, division)`，不存取整后的峰值每秒。
- **文件命名策略**：本包只产出 bytes，不落盘；产物规范后缀由 `quapeaks.FILE_SUFFIX`（`.quapeaks`）给出，`quapeaks.REAPER_SUFFIXES` 列出 REAPER 自有的 `.ReaPeaks` 拼写，供读取既有缓存时做大小写不敏感匹配。

## 安装

```bash
pip install quapeaks
```

从源码构建（需要 Rust ≥ 1.83 与 maturin；先由 stub_gen 生成类型桩，再打 wheel）：

```bash
pip install maturin
cargo run --bin stub_gen --features py   # 生成 python/quapeaks/_native.pyi（构建产物）
maturin build --release --out dist
pip install dist/*.whl
```

开发安装（构建并安装到当前虚拟环境）：

```bash
cargo run --bin stub_gen --features py   # 生成类型桩
maturin develop
```

## 快速上手

```python
import quapeaks

# 流式：适合接 ffmpeg pipe，内存有界
s = quapeaks.ReapeaksStreamer(
    sample_rate=48000,
    channels=2,
    divs=None,                 # None → 默认约 300/20/1 峰值每秒
    features=("wave",),        # ("wave",) / ("wave","spectral") / ("wave","loudness") 等任意子集
    mipmap_levels=1,           # 保留最细的 N 层
)
s.feed(chunk_bytes)            # s16le 交错 PCM，可任意分块
data = s.finish(src_timestamp=0, src_filesize=0)   # -> bytes（完整 .ReaPeaks）

# 自有方言：布局不变，仅 magic 换成 QPK+版本位
native = quapeaks.generate(pcm, sample_rate, channels, flavor="quapeaks")
assert native[:3] == b"QPK"  # native[:4] == b"QPK1"

# bulk：一次性传入整段 PCM，内部全量并行
data = quapeaks.generate(
    pcm_bytes, 48000, 2,
    features=["wave", "spectral", "loudness"],
    mipmap_levels=3,
    src_timestamp=0,
    src_filesize=0,
)
```

输入输出都是 `bytes`，不依赖 numpy。非法参数（channels < 1、features 为空或未知、mipmap_levels < 1、div 含 0 等）抛 `ValueError`。

### 参数

| 参数 | 类型 | 默认 | 说明 |
|---|---|---|---|
| `sample_rate` | int | — | 源采样率（Hz） |
| `channels` | int | — | 声道数（≥ 1） |
| `divs` | `list[int] \| None` | `None` | wave/spectral 层 division factors（升序，最细在前） |
| `features` | `list[str] \| None` | `("wave",)` | `"wave" / "spectral" / "loudness"` 任一子集 |
| `mipmap_levels` | int | `1` | 保留最细的 N 层 wave/spectral |
| `src_timestamp` | int | `0` | 写回 header 的源文件时间戳（`finish`/`generate`） |
| `src_filesize` | int | `0` | 写回 header 的源文件大小（`finish`/`generate`） |

> `ReapeaksStreamer` 的构造参数为 `(sample_rate, channels, ...)`；`generate` 的签名是 `(pcm, sample_rate, channels, ...)`。

## 批量读取单层缓存

调用方解析容器头、匹配媒体和音轨、选择层，并按声明的桶数检查长度。
以下函数接收单层原始 `bytes`，不含任何文件头或层前缀。计算期间释放 GIL。
每桶恰好 `4 * channels` 字节。两个函数先将 Python 整数 `channels` 转为有符号 32 位整数，
超出 `[-2**31, 2**31 - 1]` 时抛出 `OverflowError`。转换后声道数不在 1–255 范围内，
或末桶不完整时，抛出 `ValueError`。如果恰好少了完整的桶，只有调用方能根据层表识别。

```python
import struct
import quapeaks

# 同一时间桶，左右声道各一对 (高, 低)
wave = struct.pack("<hhhh", 16384, -100, 100, -32768)
assert quapeaks.wave_peak_bytes(wave, 2) == struct.pack("bb", -127, 64)

levels = struct.pack("<ffff", 0.5, 0.25, float("nan"), 1.0)
count, peak, mean, rms, p95 = quapeaks.loudness_stats(levels, 2)
assert (count, peak, mean, p95) == (2, 1.0, 0.75, 1.0)
```

- `wave_peak_bytes(data, channels)` 支持 QPK1 / RPKN 的小端有符号 i16 高低峰对。
  按桶取跨声道的最低和最高值，按 Python `round(x * 127 / 32768)` 量化，
  每桶输出两个有符号 i8 字节，顺序为低、高。空输入返回 `b""`。
  不适用于镜像峰 RPKM、浮点范围 RPKL 或自研单声道层。原始字节无法自识别格式，
  调用方须按 magic 和层类型分派，遇到旧格式或旧版库时保留原读取路径。
- `loudness_stats(data, channels, percentile=0.95)` 接收每声道一个小端 f32 线性电平。
  每桶仅保留有限值中的最大值，整桶无有限值则跳过。空输入或无有效桶返回 `None`。
  其余情况返回有效桶数、最大值、均值、RMS 和指定分位值的五元组。分位参数须在
  `(0, 1]` 内，越界抛出 `ValueError`。按升序第 `ceil(percentile * count)` 项取值，
  从 1 开始，不插值。均值和 RMS 使用 f64 补偿求和。线性电平通常非负。
  若桶值正负混合且大幅抵消，均值与简单累加的差异可能远超末位。
  例如单声道依次输入 `1e30, 1, -1e30` 时，补偿求和得到的均值为 1/3，逐项直接相加再求均值会得到 0。

安装本地 release wheel 后运行 `python bench/bench_read.py --seconds 60 4920 --rounds 10`。
脚本用固定种子生成双声道层，先对照 Python 结果，再交替计时。仅测两层计算与绑定调用，
不含文件读取、容器解析、Base64 编码或绘制。

## 精度与验收

- wave 层：全整数 min/max，与 Python 参考实现**逐字节一致**。
- spectral 层：±1 容差（FFT 舍入顺序差异）。
- loudness 层：f32 输出 1 ulp 容差。

三层 golden 验收：L1 单元向量（`cargo test`）、L2 差分（vs `tests/python_ref` 参考实现）、L3 REAPER 真机 fixture。详见 `docs/golden-verification.md`。

## 开发

```bash
cargo test                                              # Rust 内核单元测试（不依赖 pyo3）
cargo clippy --all-targets -- -D warnings
cargo fmt --check

cargo run --bin stub_gen --features py  # 生成类型桩（构建产物，不入 Git）
maturin develop                                         # 构建并安装到虚拟环境
python -m unittest discover -s tests -p "test_*.py"     # L2/L3 差分与 fixture 测试
```

### 项目结构

```text
Cargo.toml / pyproject.toml          # Rust 包与 maturin 构建配置
src/
  lib.rs                              # crate 根：core API + py feature 门控
  options.rs                          # 开关（features/mipmap_levels/divs）与校验
  streamer.rs                         # 流式内核（无 pyo3 依赖）
  wave.rs / spectral.rs / loudness.rs # 三种 mipmap 累加器
  format.rs                           # RPKN 字节组装
  py.rs                               # PyO3 绑定薄层（py feature）
  bin/stub_gen.rs                     # 类型桩生成器（cargo run --bin stub_gen --features py）
python/quapeaks/                      # Python 面：__init__.py 再导出 + py.typed
tests/
  test_reapeaks_rust_differential.py  # L2 差分（vs tests/python_ref）
  test_reapeaks_fixture.py            # L3 REAPER fixture 语义验证
  python_ref/                         # 带开关的 Python 参考实现
  test_data/                          # REAPER 真机 fixture（只读）
docs/                                 # 架构 / 选型 / golden 方案
```

## 文档

- `docs/architecture.md` —— 代码架构与数据流
- `docs/technical-selection.md` —— crate 选型与路线图
- `docs/golden-verification.md` —— 三层 golden 验收方案
- `reapeaks-knowledge/` —— 格式规范与 MAW 参考实现

## 版本

quapeaks 用 CalVer `2026.x.y`（= 2026 年起的发行线），与继承自 reapeaks-rs 的
`0.1.0`–`0.3.x` 序号刻意断开，避免误读成"比 reapeaks 旧"。tag 形式 `v2026.x.y`，
CI 的 `Set version from tag` 会把它同步进 `Cargo.toml` 与 `pyproject.toml`。

注意这与**容器格式版本位**是两件事：magic 第 4 字节（当前 `QPK1`）描述的是
内核实现的算法口径，只在 `format.rs::NATIVE_VERSION` 一处 bump；发行版本可以
因为文档、打包等非算法改动前进，而格式版本位不动。

## License

`MIT OR Apache-2.0`（双许可，任选其一）。
