//! PyO3 绑定（`py` feature）——薄翻译层，不含生成逻辑。
//!
//! 暴露：
//! - `wave_peak_bytes` / `loudness_stats`：对调用方选定的单层缓存做批量计算
//! - `ReapeaksStreamer`：与 Python 参考 `_ReaPeaksStreamer` 同构的类
//!   （`feed(bytes)` / `finish(src_timestamp=0, src_filesize=0) -> bytes`）
//! - `generate(pcm, sample_rate, channels, ...) -> bytes`：bulk 快速入口
//!
//! 双方言（`flavor`）：`"reapeaks"` 吐 `RPKN`（与 REAPER 真机逐字节可比，
//! 是格式正确性的独立基准）；`"quapeaks"` 同布局但吐 `QPK`+版本位，
//! 允许携带 REAPER 不认的自研层。缺省 `"reapeaks"`，即历史行为不变。
//!
//! 所有重活在 `py.detach(...)` 中执行（释放 GIL，pyo3 0.29 API）；
//! 输入输出均为 bytes，不依赖 numpy。

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyBytes;
use pyo3_stub_gen::{define_stub_info_gatherer, derive::*};

use crate::format::Flavor;
use crate::options::{Feature, OptionsError, StreamerOptions};
use crate::streamer::ReapeaksStreamer as CoreStreamer;

/// 把 crate 错误映射为 Python 异常。
fn to_py_err(err: OptionsError) -> PyErr {
    PyValueError::new_err(err.to_string())
}

/// 解析 features 参数：None → 默认 ["wave"]；否则逐名解析。
fn parse_features(features: Option<Vec<String>>) -> PyResult<Vec<Feature>> {
    let features = features.unwrap_or_else(|| vec!["wave".to_string()]);
    features
        .iter()
        .map(|name| {
            Feature::parse(name).ok_or_else(|| PyValueError::new_err(format!("未知特性名: {name}")))
        })
        .collect()
}

/// 解析 flavor 参数：None → 缺省方言（`reapeaks`，即 RPKN）。
///
/// 版本位不由调用方传入：magic 版本描述的是**本库实现的算法口径**，
/// 让外部随意指定等于允许伪造不存在的版本。
fn parse_flavor(flavor: Option<&str>) -> PyResult<Flavor> {
    match flavor {
        None => Ok(Flavor::DEFAULT),
        Some(name) => Flavor::parse(name).ok_or_else(|| {
            PyValueError::new_err(format!(
                "未知 flavor: {name}（可用 'reapeaks' | 'quapeaks'）"
            ))
        }),
    }
}

/// 流式生成器（对 Python 暴露）。
#[gen_stub_pyclass]
#[pyclass(module = "quapeaks._native")]
pub struct ReapeaksStreamer {
    inner: CoreStreamer,
}

#[gen_stub_pymethods]
#[pymethods]
impl ReapeaksStreamer {
    /// 构造。
    ///
    /// :param sample_rate: 源采样率
    /// :param channels: 声道数（>=1）
    /// :param divs: wave 层 division factors（升序）；None → 默认
    ///   300/20/1 峰值每秒（由采样率推导）
    /// :param features: 生成特性子集，``None`` 或 ``("wave",)`` 为默认；
    ///   可选 ``"wave" / "spectral" / "loudness"``
    /// :param mipmap_levels: 保留最细的 N 层（默认 1）
    /// :param flavor: 容器方言 ``"reapeaks"``（RPKN，缺省）或 ``"quapeaks"``
    ///   （QPK+版本位，允许自研层）
    #[new]
    #[pyo3(signature = (sample_rate, channels, divs=None, features=None, mipmap_levels=1,
                        flavor=None))]
    fn new(
        sample_rate: u32,
        channels: u32,
        divs: Option<Vec<u32>>,
        features: Option<Vec<String>>,
        mipmap_levels: usize,
        flavor: Option<&str>,
    ) -> PyResult<Self> {
        let features = parse_features(features)?;
        let flavor = parse_flavor(flavor)?;
        let mut options =
            StreamerOptions::new(sample_rate, channels, divs, Some(features), mipmap_levels)
                .map_err(to_py_err)?;
        options.flavor = flavor;
        let inner = CoreStreamer::new(sample_rate, channels, options).map_err(to_py_err)?;
        Ok(ReapeaksStreamer { inner })
    }

    /// 消费一个 s16le 交错字节块（可任意切分）。
    /// 重活发生在释放 GIL 的线程中。
    fn feed(
        &mut self,
        py: Python<'_>,
        #[gen_stub(override_type(type_repr = "bytes"))] data: &[u8],
    ) -> PyResult<()> {
        let inner = &mut self.inner;
        let result = py.detach(move || inner.feed(data));
        result.map_err(|e| PyValueError::new_err(e.to_string()))
    }

    /// 注入 MAW 自研波形层（单声道 int8 min/max 峰），在 `finish()` 时写入。
    ///
    /// 峰数据由上游（MAW 的 Python 波形管线，ffmpeg `-ac 1` 后逐桶取 min/max）
    /// 算好传入 —— 内核刻意不重实现提取算法。
    ///
    /// :param sample_rate: 该层自身的 PCM 采样率（不是容器头采样率）
    /// :param division: 每峰样本数；精确峰值每秒 = sample_rate / division
    /// :param peaks: `npeak * 2` 字节，逐峰 (int8 min, int8 max)
    ///
    /// 仅 `flavor="quapeaks"` 可用：该层 div token REAPER 不认识，用 RPKN 吐出
    /// 去等于把文件谎报成 REAPER 原生格式。该层恒排在数据段最末，不影响前序层。
    fn set_self_peaks(
        &mut self,
        py: Python<'_>,
        sample_rate: u32,
        division: u32,
        #[gen_stub(override_type(type_repr = "bytes"))] peaks: &[u8],
    ) -> PyResult<()> {
        let inner = &mut self.inner;
        let owned = peaks.to_vec();
        let result = py.detach(move || inner.set_self_peaks(sample_rate, division, owned));
        result.map_err(|e| PyValueError::new_err(e.to_string()))
    }

    /// 冲刷并返回完整容器字节（方言由构造期 `flavor` 决定）。
    ///
    /// `src_timestamp`/`src_filesize` 接受任意 Python int（含 >2^31 的大文件值），
    /// 按官方规格取低 32 位写入全局头。
    #[pyo3(signature = (src_timestamp=0, src_filesize=0))]
    fn finish(
        &mut self,
        py: Python<'_>,
        src_timestamp: i64,
        src_filesize: i64,
    ) -> PyResult<Py<PyBytes>> {
        let inner = &mut self.inner;
        let timestamp = low32(src_timestamp);
        let filesize = low32(src_filesize);
        let bytes = py.detach(move || inner.finish(timestamp, filesize));
        Python::attach(|py| Ok(PyBytes::new(py, &bytes).unbind()))
    }
}

/// bulk 快速入口：一次性传入全部 s16le 交错 PCM，返回完整容器字节。
///
/// 参数语义同 `ReapeaksStreamer`（含 `flavor`）；入口内部整段并行处理。
#[gen_stub_pyfunction]
#[pyfunction]
#[pyo3(signature = (pcm, sample_rate, channels, divs=None, features=None, mipmap_levels=1, src_timestamp=0, src_filesize=0, flavor=None))]
#[allow(clippy::too_many_arguments)]
fn generate(
    py: Python<'_>,
    #[gen_stub(override_type(type_repr = "bytes"))] pcm: &[u8],
    sample_rate: u32,
    channels: u32,
    divs: Option<Vec<u32>>,
    features: Option<Vec<String>>,
    mipmap_levels: usize,
    src_timestamp: i64,
    src_filesize: i64,
    flavor: Option<&str>,
) -> PyResult<Py<PyBytes>> {
    let features = parse_features(features)?;
    let flavor = parse_flavor(flavor)?;
    let mut options =
        StreamerOptions::new(sample_rate, channels, divs, Some(features), mipmap_levels)
            .map_err(to_py_err)?;
    options.flavor = flavor;
    let timestamp = low32(src_timestamp);
    let filesize = low32(src_filesize);
    let bytes = py.detach(move || -> Result<Vec<u8>, PyErr> {
        let mut streamer = CoreStreamer::new(sample_rate, channels, options).map_err(to_py_err)?;
        streamer
            .feed(pcm)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        Ok(streamer.finish(timestamp, filesize))
    })?;
    Python::attach(|py| Ok(PyBytes::new(py, &bytes).unbind()))
}

/// 将 QPK1 / RPKN 的单层交错 i16le (高, 低) 峰归约为单声道 i8 (低, 高)。
/// 输入不含容器头。空层返回空 bytes。
/// channels 超出有符号 32 位整数范围时抛 OverflowError。
/// 转换后声道数不在 1–255 范围内或末桶不完整时抛 ValueError。
#[gen_stub_pyfunction]
#[pyfunction]
fn wave_peak_bytes(
    py: Python<'_>,
    #[gen_stub(override_type(type_repr = "bytes"))] data: &[u8],
    channels: i32,
) -> PyResult<Py<PyBytes>> {
    let bytes = py
        .detach(|| crate::read::peaks(data, channels))
        .map_err(PyValueError::new_err)?;
    Ok(PyBytes::new(py, &bytes).unbind())
}

/// 对单层交错 f32le 响度取每桶有限声道最大值，返回 (有效桶数, 最大值, 均值, RMS, 分位值)。
/// percentile 取 (0, 1]，越界抛 ValueError。按 nearest rank 选择，无有效桶返回 None。
/// 均值和 RMS 使用 f64 补偿求和。正负桶值大幅抵消时，均值与简单累加的差异可能远超末位。
/// channels 超出有符号 32 位整数范围时抛 OverflowError。
/// 转换后声道数不在 1–255 范围内或末桶不完整时抛 ValueError。
#[gen_stub_pyfunction]
#[pyfunction]
#[pyo3(signature = (data, channels, percentile=0.95))]
#[allow(clippy::type_complexity)]
fn loudness_stats(
    py: Python<'_>,
    #[gen_stub(override_type(type_repr = "bytes"))] data: &[u8],
    channels: i32,
    percentile: f64,
) -> PyResult<Option<(usize, f64, f64, f64, f64)>> {
    let stats = py
        .detach(|| crate::read::loudness(data, channels, percentile))
        .map_err(PyValueError::new_err)?;
    Ok(stats.map(|s| (s.count, s.max, s.mean, s.rms, s.percentile)))
}

/// 官方规格：全局头的 mtime/size 只存 `stat()` 值的低 32 位
///（reapeaks-knowlege/reapeaks.txt，"low 32 bits"）。负数按二进制补码取低位。
fn low32(value: i64) -> u32 {
    (value as u64 & 0xFFFF_FFFF) as u32
}

#[cfg(test)]
mod tests {
    use super::low32;

    #[test]
    fn low32_takes_low_bits_of_wide_values() {
        assert_eq!(low32(2_903_746_742), 2_903_746_742); // 真实 2.7GiB 媒体
        assert_eq!(low32(0x1_0000_0005), 0x0000_0005);
        assert_eq!(low32(0x2_0000_00FF), 0x0000_00FF);
        assert_eq!(low32(-1), 0xFFFF_FFFF); // 补码低位
        assert_eq!(low32(12345), 12345);
    }
}

/// `quapeaks._native` 模块入口（`__init__.py` 再导出为公共 API）。
#[pymodule]
#[pyo3(name = "_native")]
fn quapeaks(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(wave_peak_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(loudness_stats, m)?)?;
    m.add_class::<ReapeaksStreamer>()?;
    m.add_function(wrap_pyfunction!(generate, m)?)?;
    Ok(())
}

define_stub_info_gatherer!(stub_info);
