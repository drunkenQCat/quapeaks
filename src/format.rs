//! RPKN / QPK 字节组装（header + mipmap headers + 数据段）。
//!
//! 布局（`reapeaks-knowledge/reapeaks.txt`）：
//! ```text
//! 4B magic（随方言而变，见 `Flavor`） | 1B channels | 1B mipmap_count
//! | 4B sample_rate | 4B src_timestamp | 4B src_filesize
//! | 每层 8B: <i32 div, u32 npeak>
//! | 数据段：wave 全部层 → spectral 全部层 → loudness 全部层
//! ```
//! `src_timestamp`/`src_filesize` 官方规格为 stat() 值的**低 32 位**
//!（"low 32 bits of last modified time / file size"），仅作更新检测指纹；
//! 本模块按 u32 位型原样写入，截断由入口（py.rs 的 low32）完成。
//! 本模块是纯函数组装，不关心层语义；div 符号由调用方给定
//! （wave 为正，spectral 为 `-(int)'s'`，loudness 为 `-(int)'r'`）。

/// 单层 mipmap 头：`div`（带符号）与 `peak_count`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MipmapHeader {
    /// division factor（spectral/loudness 为负 token：-ord('s') / -ord('r')）
    pub div: i32,
    /// 该层峰值数
    pub peak_count: u32,
}

/// 一组同类型的层：headers 与 data 按位置一一对应。
#[derive(Debug, Clone)]
pub struct LayerData {
    pub headers: Vec<MipmapHeader>,
    /// 每层已序列化的数据段。
    pub data: Vec<Vec<u8>>,
}

/// REAPER 原生 magic（v1.1，显式 min/max）。
pub const REAPER_MAGIC: [u8; 4] = *b"RPKN";

/// quapeaks 自有格式的**版本位**。算法口径变化时 bump 这一个常量即可，
/// magic 随之变成 `QPK2`/`QPK3`…；取可打印 ASCII 是为了 hexdump 可读、
/// 且 grep 得动（与 REAPER 用 `RPK`+`M/N/L` 同构）。
pub const NATIVE_VERSION: u8 = b'1';

/// quapeaks 自有 magic：`QPK` + 版本位。
pub const NATIVE_MAGIC: [u8; 4] = [b'Q', b'P', b'K', NATIVE_VERSION];

/// 容器方言：只决定 4B magic，其余全局头布局与层编码完全相同。
///
/// 分成两种方言的理由是基准与自由度不可兼得：
/// - 要守住「与 REAPER 真机产物逐字节一致」这条**独立于自产代码**的基准，
///   就必须能吐 `RPKN`；
/// - 要在容器里携带 REAPER 不认的自研层，就必须有自己的 magic，
///   否则版本语义会被谎报成 REAPER v1.1。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    /// REAPER 原生：吐 `RPKN`，与真机 fixture 逐字节可比。
    Reaper,
    /// quapeaks 自有：吐 `QPK` + 版本位，允许携带自研层。
    Native,
}

impl Flavor {
    /// 缺省方言：保持历史行为（`RPKN`），不改变任何既有调用方的输出。
    pub const DEFAULT: Flavor = Flavor::Reaper;

    /// 该方言的 4B magic。
    pub const fn magic(self) -> [u8; 4] {
        match self {
            Flavor::Reaper => REAPER_MAGIC,
            Flavor::Native => NATIVE_MAGIC,
        }
    }

    /// 规范名（与 `parse` 互逆）。
    pub const fn name(self) -> &'static str {
        match self {
            Flavor::Reaper => "reapeaks",
            Flavor::Native => "quapeaks",
        }
    }

    /// 从 Python 侧字符串解析：`"reapeaks" | "quapeaks"`。
    pub fn parse(s: &str) -> Option<Flavor> {
        match s {
            "reapeaks" => Some(Flavor::Reaper),
            "quapeaks" => Some(Flavor::Native),
            _ => None,
        }
    }
}

/// 组装完整容器字节。
///
/// `flavor` 只影响 4B magic。`Flavor::Reaper` 的输出与 Python 参考 `_assemble`
/// 逐字节一致（独立基准）；`Flavor::Native` 同布局但换 magic，并允许携带
/// REAPER 不认的自研层。参数顺序即数据段顺序（wave → spectral → loudness
/// → 自研层）；`layers` 之外的全局头字段由调用方给定（按官方规格取低
/// 32 位后的值）。`Flavor::Reaper` 的输出与 Python 参考 `_assemble` 逐字节一致。
pub fn assemble(
    flavor: Flavor,
    channels: u8,
    sample_rate: u32,
    src_timestamp: u32,
    src_filesize: u32,
    layers: &[LayerData],
) -> Vec<u8> {
    let mipmap_count: usize = layers.iter().map(|l| l.headers.len()).sum();
    let data_size: usize = layers
        .iter()
        .flat_map(|l| l.data.iter())
        .map(|d| d.len())
        .sum();
    let mut out = Vec::with_capacity(18 + mipmap_count * 8 + data_size);
    out.extend_from_slice(&flavor.magic());
    out.push(channels);
    debug_assert!(mipmap_count <= u8::MAX as usize);
    out.push(mipmap_count as u8);
    out.extend_from_slice(&(sample_rate as i32).to_le_bytes());
    out.extend_from_slice(&src_timestamp.to_le_bytes());
    out.extend_from_slice(&src_filesize.to_le_bytes());
    for layer in layers {
        for h in &layer.headers {
            out.extend_from_slice(&h.div.to_le_bytes());
            out.extend_from_slice(&(h.peak_count as i32).to_le_bytes());
        }
    }
    for layer in layers {
        for data in &layer.data {
            out.extend_from_slice(data);
        }
    }
    out
}

/// 由 div 与 npeak 构造 MipmapHeader（正 div 包装）。
pub const fn wave_header(div: u32, peak_count: u32) -> MipmapHeader {
    MipmapHeader {
        div: div as i32,
        peak_count,
    }
}

/// spectral token：`-(int)'s'`
pub const fn spectral_header(peak_count: u32) -> MipmapHeader {
    MipmapHeader {
        div: -('s' as i32),
        peak_count,
    }
}

/// loudness token：`-(int)'r'`
pub const fn loudness_header(peak_count: u32) -> MipmapHeader {
    MipmapHeader {
        div: -('r' as i32),
        peak_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_layout_matches_spec() {
        let wave = LayerData {
            headers: vec![wave_header(147, 3)],
            data: vec![vec![1, 2, 3, 4]],
        };
        let out = assemble(Flavor::Reaper, 2, 44100, 123, 456, &[wave]);
        // 4B magic + 1B ch + 1B count + 4B sr + 4B ts + 4B fs
        assert_eq!(&out[0..4], b"RPKN");
        assert_eq!(out[4], 2);
        assert_eq!(out[5], 1);
        // sample_rate LE u32
        assert_eq!(&out[6..10], &44100u32.to_le_bytes());
        assert_eq!(&out[10..14], &123u32.to_le_bytes());
        assert_eq!(&out[14..18], &456u32.to_le_bytes());
        // mipmap header: div(147) LE, npeak(3) LE
        assert_eq!(&out[18..22], &147i32.to_le_bytes());
        assert_eq!(&out[22..26], &3i32.to_le_bytes());
        // data
        assert_eq!(&out[26..], &[1, 2, 3, 4]);
    }

    #[test]
    fn data_section_concatenated_in_layer_order() {
        let wave = LayerData {
            headers: vec![wave_header(4, 1)],
            data: vec![vec![1, 2]],
        };
        let spec = LayerData {
            headers: vec![spectral_header(1)],
            data: vec![vec![3, 4]],
        };
        let loud = LayerData {
            headers: vec![loudness_header(1)],
            data: vec![vec![5, 6]],
        };
        let out = assemble(Flavor::Reaper, 1, 8000, 0, 0, &[wave, spec, loud]);
        assert_eq!(out[5], 3); // mipmap_count
        assert_eq!(&out[42..], &[1, 2, 3, 4, 5, 6]); // 18 头 + 3*8 mipmap 头 = 42
    }

    #[test]
    fn byte_order_little_endian() {
        let wave = LayerData {
            headers: vec![wave_header(0x0102_0304, 0x0506_0708)],
            data: vec![vec![1]],
        };
        let out = assemble(
            Flavor::Reaper,
            1,
            0x0A0B_0C0D,
            0x1112_1314,
            0x1516_1718,
            &[wave],
        );
        assert_eq!(&out[6..10], &[0x0D, 0x0C, 0x0B, 0x0A]);
        assert_eq!(&out[10..14], &[0x14, 0x13, 0x12, 0x11]);
        assert_eq!(&out[14..18], &[0x18, 0x17, 0x16, 0x15]);
        assert_eq!(&out[18..22], &[0x04, 0x03, 0x02, 0x01]);
        assert_eq!(&out[22..26], &[0x08, 0x07, 0x06, 0x05]);
    }

    #[test]
    fn negative_tokens_for_spectral_and_loudness() {
        assert_eq!(spectral_header(1).div, -('s' as i32));
        assert_eq!(loudness_header(1).div, -('r' as i32));
        assert!(wave_header(100, 1).div > 0);
    }
    #[test]
    fn reaper_flavor_keeps_rpkn_magic() {
        assert_eq!(Flavor::Reaper.magic(), *b"RPKN");
        assert_eq!(Flavor::Reaper, Flavor::DEFAULT);
    }

    #[test]
    fn native_flavor_magic_is_same_length_and_printable() {
        let magic = Flavor::Native.magic();
        assert_eq!(magic.len(), Flavor::Reaper.magic().len(), "magic 必须同长");
        assert_eq!(&magic[0..3], b"QPK");
        assert!(
            magic[3].is_ascii_graphic(),
            "版本位取可打印 ASCII，保证 hexdump/grep 可用"
        );
        assert_eq!(magic, NATIVE_MAGIC);
        assert_eq!(NATIVE_MAGIC[3], NATIVE_VERSION);
    }

    #[test]
    fn flavors_differ_only_in_magic() {
        let wave = LayerData {
            headers: vec![wave_header(147, 3)],
            data: vec![vec![1, 2, 3, 4]],
        };
        let layers = [wave];
        let reaper = assemble(Flavor::Reaper, 2, 44100, 123, 456, &layers);
        let native = assemble(Flavor::Native, 2, 44100, 123, 456, &layers);
        assert_eq!(reaper.len(), native.len(), "方言不得改变字节数");
        assert_eq!(&reaper[4..], &native[4..], "除 magic 外必须逐字节相同");
        assert_eq!(&reaper[0..4], b"RPKN");
        assert_eq!(&native[0..4], &NATIVE_MAGIC);
    }

    #[test]
    fn flavor_names_round_trip_and_reject_unknown() {
        for flavor in [Flavor::Reaper, Flavor::Native] {
            assert_eq!(Flavor::parse(flavor.name()), Some(flavor));
        }
        assert_eq!(Flavor::parse(""), None);
        assert_eq!(Flavor::parse("moypeaks"), None);
        assert_eq!(Flavor::parse("RPKN"), None);
    }

    #[test]
    fn large_filesize_written_as_low_32_bits() {
        // 官方规格：size 字段为 stat() 值的低 32 位（"low 32 bits of file size"）。
        // 2_903_746_742 (>2^31) 是真实 2.7GiB 媒体的大小，REAPER 真机写出的
        // 字节即 b6 a8 13 ad（u32 位型，按 i32 解读才会显示为负数）。
        let wave = LayerData {
            headers: vec![wave_header(160, 1)],
            data: vec![vec![0]],
        };
        let out = assemble(
            Flavor::Reaper,
            2,
            48_000,
            1_704_691_847,
            2_903_746_742,
            &[wave],
        );
        assert_eq!(&out[10..14], &[0x87, 0x88, 0x9B, 0x65]);
        assert_eq!(&out[14..18], &[0xB6, 0xA8, 0x13, 0xAD]);
        // i64 → 低 32 位的截断由入口 low32 完成（见 py.rs），此处验证
        // u32 位型原样落盘、不做任何二次解释。
    }
}
