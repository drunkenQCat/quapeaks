//! Pure computations on a single, caller-selected cache layer.

fn rows(data: &[u8], channels: i32) -> Result<std::slice::ChunksExact<'_, u8>, &'static str> {
    if !(1..=255).contains(&channels) {
        return Err("channels must be in 1..=255");
    }
    // Both an i16 peak pair and an f32 level occupy four bytes per channel.
    let rows = data.chunks_exact(4 * channels as usize);
    if !rows.remainder().is_empty() {
        return Err("incomplete channel row");
    }
    Ok(rows)
}

pub(crate) fn peaks(data: &[u8], channels: i32) -> Result<Vec<u8>, &'static str> {
    let rows = rows(data, channels)?;
    let mut out = Vec::with_capacity(rows.len() * 2);
    // Round x * 127 / 2^15 exactly. Signed shift gives the floor even for
    // negatives. Adding just under half rounds ties down, except when the
    // floor is odd, in which case we add the full half to reach the even side.
    let encode = |x: i16| {
        let scaled = i32::from(x) * 127;
        let odd = (scaled >> 15) & 1;
        ((scaled + 16383 + odd) >> 15) as u8
    };
    for row in rows {
        let (mut low, mut high) = (i16::MAX, i16::MIN);
        for pair in row.chunks_exact(4) {
            high = high.max(i16::from_le_bytes([pair[0], pair[1]]));
            low = low.min(i16::from_le_bytes([pair[2], pair[3]]));
        }
        out.extend([encode(low), encode(high)]);
    }
    Ok(out)
}

#[derive(Debug, PartialEq)]
pub(crate) struct Stats {
    pub count: usize,
    pub max: f64,
    pub mean: f64,
    pub rms: f64,
    pub percentile: f64,
}

// Neumaier summation keeps small contributions when levels differ greatly.
#[derive(Default)]
struct Sum {
    value: f64,
    correction: f64,
}

impl Sum {
    fn add(&mut self, x: f64) {
        let s = self.value + x;
        self.correction += if self.value.abs() >= x.abs() {
            (self.value - s) + x
        } else {
            (x - s) + self.value
        };
        self.value = s;
    }

    fn total(self) -> f64 {
        self.value + self.correction
    }
}

pub(crate) fn loudness(
    data: &[u8],
    channels: i32,
    percentile: f64,
) -> Result<Option<Stats>, &'static str> {
    if !(0.0 < percentile && percentile <= 1.0) {
        return Err("percentile must be in (0, 1]");
    }
    let rows = rows(data, channels)?;
    let mut values = Vec::with_capacity(rows.len());
    let (mut sum, mut squares) = (Sum::default(), Sum::default());
    let mut max = f64::NEG_INFINITY;
    for row in rows {
        let mut level = f64::NEG_INFINITY;
        for sample in row.chunks_exact(4) {
            let x = f32::from_le_bytes(sample.try_into().unwrap());
            if x.is_finite() {
                level = level.max(f64::from(x));
            }
        }
        if level.is_finite() {
            values.push(level);
            max = max.max(level);
            sum.add(level);
            squares.add(level * level);
        }
    }
    let count = values.len();
    if count == 0 {
        return Ok(None);
    }
    let n = count as f64;
    let rank = ((percentile * n).ceil() as usize).clamp(1, count);
    let selected = *values.select_nth_unstable_by(rank - 1, f64::total_cmp).1;
    Ok(Some(Stats {
        count,
        max,
        mean: sum.total() / n,
        rms: (squares.total() / n).sqrt(),
        percentile: selected,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_min_max_and_rounding() {
        let data = [16384i16, -1, 1, -16384, 32767, 0, 0, -32768]
            .map(i16::to_le_bytes)
            .concat();
        assert_eq!(peaks(&data, 2).unwrap(), [192, 64, 129, 127]);
        assert!(peaks(&data[..7], 2).is_err());
    }

    #[test]
    fn skip_invalid_channels_before_selecting_rank() {
        let data = [f32::NAN, -2., f32::INFINITY, f32::NEG_INFINITY, 1., 2.]
            .map(f32::to_le_bytes)
            .concat();
        let stats = loudness(&data, 2, 0.5).unwrap().unwrap();
        assert_eq!(
            (
                stats.count,
                stats.max,
                stats.mean,
                stats.rms,
                stats.percentile
            ),
            (2, 2., 0., 2., -2.)
        );
        assert_eq!(loudness(&[], 1, 0.95), Ok(None));
        assert!(loudness(&[], 0, 0.95).is_err());
    }
}
