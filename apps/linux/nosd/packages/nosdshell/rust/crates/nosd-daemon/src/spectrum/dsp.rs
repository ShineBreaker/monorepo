//! 纯 Safe Rust 音频频谱 DSP：Radix-2 Cooley-Tukey FFT、Hann 窗、对数频率分箱、
//! Monstercat 风格邻柱平滑、指数衰减、AGC 归一化与静音检测。
//!
//! 零外部 crate；所有计算均为 `f32`/`f64` 标量运算与 `std` 容器操作。

pub const DEFAULT_BAR_COUNT: usize = 32;
pub const MIN_BAR_COUNT: usize = 16;
pub const MAX_BAR_COUNT: usize = 64;

/// 默认 FFT 点数；也支持 1024（见 [`SpectrumAnalyzer::with_fft_size`]）。
pub const FFT_SIZE: usize = 2048;
pub const SAMPLE_RATE: u32 = 44_100;

/// 对数频率分箱的起止频率。
pub const MIN_FREQ_HZ: f32 = 50.0;
pub const MAX_FREQ_HZ: f32 = 16_000.0;

/// 静音判定的 RMS 阈值（约 -54 dBFS）。
pub const SILENCE_RMS_THRESHOLD: f32 = 0.002;
/// 连续低于 RMS 阈值超过该时长后进入静音态。
pub const SILENCE_DURATION_MS: u64 = 500;

/// 柱值每帧向下的指数衰减系数。
pub const BAR_DECAY: f32 = 0.82;
/// AGC 峰值缓慢回落系数。
const AGC_DECAY: f32 = 0.90;
/// 低于该峰值幅度视为无有效频谱，避免 DC 残差被 AGC 放大。
const MIN_SPECTRUM_PEAK: f32 = 1.0e-4;
/// Hann 窗的最大邻柱平滑距离衰减底数。
const MONSTERCAT_BASE: f32 = 0.5;

/// 一帧频谱分析的静音状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SilenceState {
    /// 有音频输入（或尚未满足静音时长）。
    Active,
    /// 连续低 RMS 达到 500 ms；`bars` 为全零。
    Silent,
}

/// 单帧输出：归一化到 `[0.0, 1.0]` 的柱值与静音状态。
#[derive(Debug, Clone, PartialEq)]
pub struct SpectrumFrame {
    pub bars: Vec<f32>,
    pub silence: SilenceState,
}

/// 返回第 `index` 柱覆盖的 `[f0, f1)` 频率范围（Hz）。
///
/// 分箱按 `bar_count` 在 [`MIN_FREQ_HZ`, [`MAX_FREQ_HZ`] 上等对数分布。
pub fn bar_frequency_range(bar_count: usize, index: usize) -> (f32, f32) {
    let ratio = MAX_FREQ_HZ / MIN_FREQ_HZ;
    let f0 = MIN_FREQ_HZ * ratio.powf(index as f32 / bar_count as f32);
    let f1 = MIN_FREQ_HZ * ratio.powf((index + 1) as f32 / bar_count as f32);
    (f0, f1)
}

/// 原地 Radix-2 Cooley-Tukey FFT（长度必须为 2 的幂）。
///
/// `re` / `im` 分别存放实部与虚部，变换后原位为频域结果。
fn fft_in_place(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert_eq!(n, im.len());
    debug_assert!(n.is_power_of_two());
    if n <= 1 {
        return;
    }

    // 位反转置换
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    // 蝶形运算
    let mut len = 2usize;
    while len <= n {
        let angle = -2.0 * std::f64::consts::PI / len as f64;
        let wlen_re = angle.cos() as f32;
        let wlen_im = angle.sin() as f32;
        let half = len / 2;
        let mut start = 0usize;
        while start < n {
            let mut w_re = 1.0f32;
            let mut w_im = 0.0f32;
            for k in 0..half {
                let i = start + k;
                let other = i + half;
                let u_re = re[i];
                let u_im = im[i];
                let v_re = re[other] * w_re - im[other] * w_im;
                let v_im = re[other] * w_im + im[other] * w_re;
                re[i] = u_re + v_re;
                im[i] = u_im + v_im;
                re[other] = u_re - v_re;
                im[other] = u_im - v_im;

                let next_re = w_re * wlen_re - w_im * wlen_im;
                let next_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
                w_im = next_im;
            }
            start += len;
        }
        len <<= 1;
    }
}

/// Monstercat 风格邻柱平滑：每个柱与其它柱按 `0.5^距离` 衰减后取最大值。
///
/// 峰值本身保持不变，邻近柱按距离递减地获得峰值的一部分，形成平滑的频谱轮廓。
pub fn monstercat_smooth(bars: &[f32]) -> Vec<f32> {
    let n = bars.len();
    let mut out = vec![0.0f32; n];
    for (i, slot) in out.iter_mut().enumerate() {
        let mut value = bars[i];
        for (j, &other) in bars.iter().enumerate() {
            if i == j {
                continue;
            }
            let distance = i.abs_diff(j) as i32;
            let attenuated = other * MONSTERCAT_BASE.powi(distance);
            if attenuated > value {
                value = attenuated;
            }
        }
        *slot = value;
    }
    out
}

/// 将归一化柱值打包为 little-endian `f32` 字节流，供 CBOR `Value::Bytes` 直接承载。
///
/// 与 `bridge/src/ring_series.cpp` 的 `NosdSpectrum::setBytes` 按 4 字节小端解包
/// 的实现字节级兼容。
pub fn encode_bars_f32le(bars: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bars.len() * 4);
    for &bar in bars {
        out.extend_from_slice(&bar.to_le_bytes());
    }
    out
}

/// 有状态的频谱分析器：维护最近 FFT 窗口、静音计时、AGC 与柱值衰减。
pub struct SpectrumAnalyzer {
    bar_count: usize,
    sample_rate: u32,
    fft_size: usize,
    window: Vec<f32>,
    ring: Vec<f32>,
    ring_pos: usize,
    ring_len: usize,
    silent_samples: u64,
    silent: bool,
    bars: Vec<f32>,
    agc_peak: f32,
    re: Vec<f32>,
    im: Vec<f32>,
}

impl SpectrumAnalyzer {
    /// 使用默认 2048 点 FFT 构造分析器。
    pub fn new(bar_count: usize, sample_rate: u32) -> Self {
        Self::with_fft_size(bar_count, sample_rate, FFT_SIZE)
    }

    /// 指定 FFT 点数（仅支持 1024 / 2048）构造分析器。
    pub fn with_fft_size(bar_count: usize, sample_rate: u32, fft_size: usize) -> Self {
        assert!(
            fft_size == 1024 || fft_size == 2048,
            "fft_size must be 1024 or 2048"
        );
        assert!(
            (MIN_BAR_COUNT..=MAX_BAR_COUNT).contains(&bar_count),
            "bar_count must be within 16..=64"
        );
        assert!(sample_rate > 0, "sample_rate must be positive");

        let window = (0..fft_size)
            .map(|n| {
                let x = 2.0 * std::f32::consts::PI * n as f32 / (fft_size as f32 - 1.0);
                0.5 * (1.0 - x.cos())
            })
            .collect();

        Self {
            bar_count,
            sample_rate,
            fft_size,
            window,
            ring: vec![0.0; fft_size],
            ring_pos: 0,
            ring_len: 0,
            silent_samples: 0,
            silent: false,
            bars: vec![0.0; bar_count],
            agc_peak: 0.0,
            re: vec![0.0; fft_size],
            im: vec![0.0; fft_size],
        }
    }

    pub fn bar_count(&self) -> usize {
        self.bar_count
    }

    /// 调整柱数量，保留样本窗口、AGC 与静音状态。
    pub fn set_bar_count(&mut self, bar_count: usize) {
        assert!(
            (MIN_BAR_COUNT..=MAX_BAR_COUNT).contains(&bar_count),
            "bar_count must be within 16..=64"
        );
        if self.bar_count != bar_count {
            self.bar_count = bar_count;
            self.bars = vec![0.0; bar_count];
        }
    }

    /// 当前是否处于静音态。
    pub fn is_silent(&self) -> bool {
        self.silent
    }

    /// 输入一段 PCM 样本：写入滑动窗口并累计静音时长。
    ///
    /// 静音计时按样本数换算时间（`样本数 / sample_rate`），与调用分块大小无关。
    pub fn feed(&mut self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        let mut sum_sq = 0.0f64;
        for &raw in samples {
            let sample = if raw.is_finite() {
                raw.clamp(-1.0, 1.0)
            } else {
                0.0
            };
            sum_sq += f64::from(sample) * f64::from(sample);
            self.ring[self.ring_pos] = sample;
            self.ring_pos += 1;
            if self.ring_pos == self.fft_size {
                self.ring_pos = 0;
            }
            if self.ring_len < self.fft_size {
                self.ring_len += 1;
            }
        }

        let rms = (sum_sq / samples.len() as f64).sqrt() as f32;
        if rms < SILENCE_RMS_THRESHOLD {
            self.silent_samples = self
                .silent_samples
                .saturating_add(samples.len() as u64);
            let threshold_samples =
                u64::from(self.sample_rate) * SILENCE_DURATION_MS / 1000;
            if self.silent_samples >= threshold_samples {
                self.silent = true;
            }
        } else {
            self.silent_samples = 0;
            self.silent = false;
        }
    }

    /// 基于当前滑动窗口计算一帧频谱柱值。
    ///
    /// 静音态返回全零 `bars` 与 [`SilenceState::Silent`]；否则输出归一化到
    /// `[0.0, 1.0]` 的柱值并应用指数衰减。
    pub fn analyze(&mut self) -> SpectrumFrame {
        if self.silent {
            self.bars.fill(0.0);
            self.agc_peak = 0.0;
            return SpectrumFrame {
                bars: vec![0.0; self.bar_count],
                silence: SilenceState::Silent,
            };
        }

        let n = self.fft_size;
        let present = self.ring_len;
        // 将最新样本对齐到窗口末尾（未填充的前段补零）。
        let offset = n - present;
        let mut sum = 0.0f32;
        for i in 0..n {
            let sample = if i < offset {
                0.0
            } else if present == n {
                self.ring[(self.ring_pos + i) % n]
            } else {
                self.ring[i - offset]
            };
            self.re[i] = sample;
            self.im[i] = 0.0;
            if i >= offset {
                sum += sample;
            }
        }
        // 去均值（仅对实际样本），Hann 加窗。
        let mean = if present > 0 {
            sum / present as f32
        } else {
            0.0
        };
        for i in 0..offset {
            self.re[i] = 0.0;
        }
        for i in offset..n {
            self.re[i] = (self.re[i] - mean) * self.window[i];
        }

        fft_in_place(&mut self.re, &mut self.im);

        let half = n / 2;
        let scale = 2.0 / n as f32;
        let nyquist = self.sample_rate as f32 / 2.0;
        let max_freq = MAX_FREQ_HZ.min(nyquist);
        let ratio = max_freq / MIN_FREQ_HZ;
        let df = self.sample_rate as f32 / n as f32;
        // 预计算每个 bin 的幅度（只保留 1..=half，排除 DC）。
        let mut mags = vec![0.0f32; half + 1];
        for (k, mag) in mags.iter_mut().enumerate().take(half + 1).skip(1) {
            let re = self.re[k];
            let im = self.im[k];
            *mag = (re * re + im * im).sqrt() * scale;
        }
        let mut raw = vec![0.0f32; self.bar_count];

        // 按 bin 频率区间与柱频带的交叠长度加权平均（单位分解，避免跨柱重复计数）。
        for (bar, slot) in raw.iter_mut().enumerate() {
            let f0 = MIN_FREQ_HZ * ratio.powf(bar as f32 / self.bar_count as f32);
            let f1 = MIN_FREQ_HZ * ratio.powf((bar + 1) as f32 / self.bar_count as f32);
            let mut weighted_sum = 0.0f32;
            let mut weight_total = 0.0f32;
            for (k, &mag) in mags.iter().enumerate().take(half + 1).skip(1) {
                let center = k as f32 * df;
                let low = (center - 0.5 * df).max(f0);
                let high = (center + 0.5 * df).min(f1);
                let overlap = high - low;
                if overlap > 0.0 {
                    weighted_sum += mag * overlap;
                    weight_total += overlap;
                }
            }
            *slot = if weight_total > 0.0 {
                weighted_sum / weight_total
            } else {
                0.0
            };
        }

        let frame_peak = raw.iter().copied().fold(0.0f32, f32::max);
        let has_signal = frame_peak >= MIN_SPECTRUM_PEAK;
        if has_signal {
            if frame_peak > self.agc_peak {
                self.agc_peak = frame_peak;
            } else {
                self.agc_peak = (self.agc_peak * AGC_DECAY).max(frame_peak);
            }
        } else {
            self.agc_peak *= AGC_DECAY;
        }
        let smoothed = if has_signal {
            monstercat_smooth(&raw)
        } else {
            vec![0.0f32; self.bar_count]
        };
        let peak_for_norm = self.agc_peak.max(MIN_SPECTRUM_PEAK);

        for (i, slot) in self.bars.iter_mut().enumerate() {
            let target = if has_signal {
                (smoothed[i] / peak_for_norm).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let previous = *slot;
            *slot = if target >= previous {
                target
            } else {
                (previous * BAR_DECAY).max(target)
            };
        }

        SpectrumFrame {
            bars: self.bars.clone(),
            silence: SilenceState::Active,
        }
    }
}
