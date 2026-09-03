//! MAW 自研波形层：单声道 int8 min/max 峰，自带 `(sample_rate, division)`。
//!
//! 为什么需要单独一层：`.quapeaks` 里的 wave mipmap 由内核从喂入的 PCM 算出，
//! 而 MAW 自研波形是 `maw/waveform.py` 用**另一条** ffmpeg 管线
//! （`-map 0:a:0 -ac 1 -ar <pcm_sample_rate>`）独立算出来的。两者采样率不同、
//! 声道数不同（该层恒单声道）、量化也不同（i8 vs i16），互相都推导不出来。
//! 把波形数据从工程 JSON 里剥离出去之后，这一层就是自研波形唯一的归宿。
//!
//! 层数据段布局（`npeak` 记峰值数，**不含**前缀）：
//!
//! ```text
//! 4B sample_rate(u32 LE) | 4B division(u32 LE) | npeak × 2B（int8 min, int8 max）
//! ```
//!
//! 故该层数据段总长 = `PREFIX_LEN + npeak * BYTES_PER_PEAK`。这与其他层的
//! `channels × npeak × 单位宽` 公式**不同**，读取方必须按 `div == DIV_SELF`
//! 分支处理，且绝不能用全局头的 `channels`。
//!
//! `sample_rate`/`division` 双双入库而不是存取整后的峰值每秒：16 kHz ÷ 53
//! = 301.8868 一旦取整成 302，按比例缩放会让 900 s 末端错 331 ms。精确刻度
//! 只能由 `(sample_rate, division)` 承载。

use crate::format::MipmapHeader;

/// 层类型 token：`-(int)'m'`（m = 自研波形）。
pub const DIV_SELF: i32 = -('m' as i32);

/// 层数据段前缀长度：u32 sample_rate + u32 division。
pub const PREFIX_LEN: usize = 8;

/// 每峰字节数：int8 min + int8 max。
pub const BYTES_PER_PEAK: usize = 2;

/// 本层声道数恒为 1（提取侧 ffmpeg 已 `-ac 1`）。
pub const CHANNELS: usize = 1;

/// 自研波形层数据不合法。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelfWaveError {
    /// 峰数据为空
    Empty,
    /// 字节数不是 2 的整数倍（峰数无法整除）
    OddLength(usize),
    /// division 为 0，刻度无法还原
    ZeroDivision,
    /// sample_rate 为 0，刻度无法还原
    ZeroSampleRate,
}

impl std::fmt::Display for SelfWaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SelfWaveError::Empty => write!(f, "自研波形峰数据不能为空"),
            SelfWaveError::OddLength(n) => {
                write!(f, "自研波形字节数 {n} 不是 {BYTES_PER_PEAK} 的整数倍")
            }
            SelfWaveError::ZeroDivision => write!(f, "division 必须 >= 1"),
            SelfWaveError::ZeroSampleRate => write!(f, "sample_rate 必须 >= 1"),
        }
    }
}

impl std::error::Error for SelfWaveError {}

/// 一帧已算好的自研波形。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfWave {
    sample_rate: u32,
    division: u32,
    peaks: Vec<u8>,
}

impl SelfWave {
    /// 由上游算好的峰数据构造。
    pub fn new(sample_rate: u32, division: u32, peaks: Vec<u8>) -> Result<Self, SelfWaveError> {
        if peaks.is_empty() {
            return Err(SelfWaveError::Empty);
        }
        if peaks.len() % BYTES_PER_PEAK != 0 {
            return Err(SelfWaveError::OddLength(peaks.len()));
        }
        if division == 0 {
            return Err(SelfWaveError::ZeroDivision);
        }
        if sample_rate == 0 {
            return Err(SelfWaveError::ZeroSampleRate);
        }
        Ok(Self {
            sample_rate,
            division,
            peaks,
        })
    }

    /// 从一段层数据还原（用于自检与往返测试）。
    pub fn from_section(section: &[u8]) -> Result<Self, SelfWaveError> {
        if section.len() < PREFIX_LEN {
            return Err(SelfWaveError::OddLength(section.len()));
        }
        let sample_rate = u32::from_le_bytes([section[0], section[1], section[2], section[3]]);
        let division = u32::from_le_bytes([section[4], section[5], section[6], section[7]]);
        Self::new(sample_rate, division, section[PREFIX_LEN..].to_vec())
    }

    /// 峰值数（不含前缀）。
    pub fn peak_count(&self) -> usize {
        self.peaks.len() / BYTES_PER_PEAK
    }

    /// 本层声道数，恒 1。
    pub const fn channels(&self) -> usize {
        CHANNELS
    }

    /// 该层的 mipmap 头：`div = DIV_SELF`，`npeak = 峰值数`。
    pub fn header(&self) -> MipmapHeader {
        MipmapHeader {
            div: DIV_SELF,
            peak_count: self.peak_count() as u32,
        }
    }

    /// 该层完整数据段（前缀 + 峰）。
    pub fn section(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(PREFIX_LEN + self.peaks.len());
        out.extend_from_slice(&self.sample_rate.to_le_bytes());
        out.extend_from_slice(&self.division.to_le_bytes());
        out.extend_from_slice(&self.peaks);
        out
    }

    /// 数据段字节数：`PREFIX_LEN + npeak * BYTES_PER_PEAK`。
    pub fn section_len(&self) -> usize {
        PREFIX_LEN + self.peaks.len()
    }

    /// 由 `div` 判定某层是否为本层。
    pub const fn is_self_div(div: i32) -> bool {
        div == DIV_SELF
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave() -> SelfWave {
        SelfWave::new(1000, 10, vec![1, 2, 3, 4, 5, 6]).unwrap()
    }

    #[test]
    fn token_is_negative_m_and_unique() {
        // 直接钉住落盘的 4 字节：两侧都是字面量的断言等于没断言，而 token 一旦
        // 被无声改动，后果是解析器把该层按别的宽度读、后续偏移全错。
        assert_eq!(DIV_SELF.to_le_bytes(), [0x93, 0xFF, 0xFF, 0xFF]);
        // 不得与既有 token 撞车（这些值来自 REAPER 侧约定，不可复用）
        for taken in [-('s' as i32), -('g' as i32), -('r' as i32), -('l' as i32)] {
            assert_ne!(DIV_SELF, taken);
        }
        // 「必须是负 token」这条不变式已由上面的字节断言蕴含
        // （0xFF,0xFF,0xFF,0x93 小端 = i32 -109），无需再写常量比较。
    }

    #[test]
    fn header_counts_peaks_not_bytes() {
        let w = wave();
        let h = w.header();
        assert_eq!(h.div, DIV_SELF);
        assert_eq!(h.peak_count, 3, "3 对 i8 峰 = 6 字节，npeak 记 3");
    }

    #[test]
    fn section_layout_is_prefix_then_peaks() {
        let w = wave();
        let s = w.section();
        assert_eq!(s.len(), PREFIX_LEN + 6);
        assert_eq!(&s[0..4], &1000u32.to_le_bytes());
        assert_eq!(&s[4..8], &10u32.to_le_bytes());
        assert_eq!(&s[8..], &[1, 2, 3, 4, 5, 6]);
        assert_eq!(w.section_len(), s.len());
    }

    #[test]
    fn section_round_trips() {
        let w = wave();
        let back = SelfWave::from_section(&w.section()).unwrap();
        assert_eq!(back, w);
        assert_eq!(back.peak_count(), 3);
        assert_eq!(back.channels(), 1);
    }

    #[test]
    fn rate_and_division_are_kept_exact_not_rounded() {
        // 16 kHz / 53 = 301.8868…：层必须原样携带两个数，供调用方算精确刻度
        let w = SelfWave::new(16000, 53, vec![0u8; 200]).unwrap();
        let s = w.section();
        assert_eq!(u32::from_le_bytes([s[0], s[1], s[2], s[3]]), 16000);
        assert_eq!(u32::from_le_bytes([s[4], s[5], s[6], s[7]]), 53);
        assert_eq!(w.peak_count(), 100);
    }

    #[test]
    fn rejects_bad_input() {
        assert_eq!(SelfWave::new(1000, 10, vec![]), Err(SelfWaveError::Empty));
        assert_eq!(
            SelfWave::new(1000, 10, vec![1, 2, 3]),
            Err(SelfWaveError::OddLength(3))
        );
        assert_eq!(
            SelfWave::new(1000, 0, vec![1, 2]),
            Err(SelfWaveError::ZeroDivision)
        );
        assert_eq!(
            SelfWave::new(0, 10, vec![1, 2]),
            Err(SelfWaveError::ZeroSampleRate)
        );
        assert_eq!(
            SelfWave::from_section(&[0u8; 4]),
            Err(SelfWaveError::OddLength(4))
        );
    }
}
