//! 判定窗口（计划 §3.3）：与 osu!mania 官方一致；配置可整体覆盖。
//!
//! | 判定 | 公式 | OD=8 |
//! | --- | --- | --- |
//! | MAX | 16.5（固定） | 16.5 |
//! | 300 | 64−3×OD | 40 |
//! | 200 | 97−3×OD | 73 |
//! | 100 | 127−3×OD | 103 |
//! | 50 | 151−3×OD | 127 |
//! | Miss 阈值 | 188−3×OD | 164 |

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Judgement {
    Max,
    Perfect300,
    Good200,
    Ok100,
    Meh50,
    Miss,
}

impl Judgement {
    /// ACC 分值（320 分制）。
    pub fn acc_value(self) -> u32 {
        match self {
            Judgement::Max => 320,
            Judgement::Perfect300 => 300,
            Judgement::Good200 => 200,
            Judgement::Ok100 => 100,
            Judgement::Meh50 => 50,
            Judgement::Miss => 0,
        }
    }

    /// 显示名（判定字）。
    pub fn label(self) -> &'static str {
        match self {
            Judgement::Max => "MAX",
            Judgement::Perfect300 => "300",
            Judgement::Good200 => "200",
            Judgement::Ok100 => "100",
            Judgement::Meh50 => "50",
            Judgement::Miss => "MISS",
        }
    }
}

/// 半宽 ms。`miss` 为 Miss 阈值（超过即 Miss）。
#[derive(Debug, Clone, Copy)]
pub struct JudgementWindows {
    pub max: f64,
    pub n300: f64,
    pub n200: f64,
    pub n100: f64,
    pub n50: f64,
    pub miss: f64,
}

impl JudgementWindows {
    pub fn from_od(od: f32) -> Self {
        let od = od as f64;
        Self {
            max: 16.5,
            n300: 64.0 - 3.0 * od,
            n200: 97.0 - 3.0 * od,
            n100: 127.0 - 3.0 * od,
            n50: 151.0 - 3.0 * od,
            miss: 188.0 - 3.0 * od,
        }
    }

    /// 窗口内命中返回判定；未进窗返回 None（空击，不吞音符）。
    pub fn judge_offset(&self, offset_ms: f64) -> Option<Judgement> {
        let a = offset_ms.abs();
        if a <= self.max {
            Some(Judgement::Max)
        } else if a <= self.n300 {
            Some(Judgement::Perfect300)
        } else if a <= self.n200 {
            Some(Judgement::Good200)
        } else if a <= self.n100 {
            Some(Judgement::Ok100)
        } else if a <= self.n50 {
            Some(Judgement::Meh50)
        } else {
            None
        }
    }

    /// Miss 阈值判定：`offset > W_miss` 即 Miss（与 `judge_offset` 的 None 一致）。
    pub fn is_miss(&self, offset_ms: f64) -> bool {
        offset_ms.abs() > self.miss
    }
}

/// 配置覆盖（`[windows]`，全 None 时用 OD 公式）。
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsOverride {
    pub max: Option<f64>,
    pub n300: Option<f64>,
    pub n200: Option<f64>,
    pub n100: Option<f64>,
    pub n50: Option<f64>,
    pub miss: Option<f64>,
}

impl WindowsOverride {
    /// 应用覆盖；None 字段保持 OD 公式值。
    pub fn apply(self, base: JudgementWindows) -> JudgementWindows {
        JudgementWindows {
            max: self.max.unwrap_or(base.max),
            n300: self.n300.unwrap_or(base.n300),
            n200: self.n200.unwrap_or(base.n200),
            n100: self.n100.unwrap_or(base.n100),
            n50: self.n50.unwrap_or(base.n50),
            miss: self.miss.unwrap_or(base.miss),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn od8_table_matches_plan() {
        let w = JudgementWindows::from_od(8.0);
        assert_eq!(w.max, 16.5);
        assert_eq!(w.n300, 40.0);
        assert_eq!(w.n200, 73.0);
        assert_eq!(w.n100, 103.0);
        assert_eq!(w.n50, 127.0);
        assert_eq!(w.miss, 164.0);
    }

    #[test]
    fn window_edges_belong_to_outer_judgement() {
        // 边界归属：≤ 内层窗口 → 内层判定（半开外边界）
        let w = JudgementWindows::from_od(8.0);
        assert_eq!(w.judge_offset(16.5), Some(Judgement::Max));
        assert_eq!(w.judge_offset(-16.5), Some(Judgement::Max));
        assert_eq!(w.judge_offset(16.5001), Some(Judgement::Perfect300));
        assert_eq!(w.judge_offset(40.0), Some(Judgement::Perfect300));
        assert_eq!(w.judge_offset(40.0001), Some(Judgement::Good200));
        // 50 窗口（±127）之外：按键为空击（不吞音符）；Miss 由超时扫描产生
        assert_eq!(w.judge_offset(127.0), Some(Judgement::Meh50));
        assert_eq!(w.judge_offset(127.0001), None);
        assert_eq!(w.judge_offset(164.0), None);
        assert!(w.is_miss(164.0001)); // 超过 Miss 阈值
        assert!(!w.is_miss(164.0));
    }

    #[test]
    fn od0_and_od10_sane() {
        let lo = JudgementWindows::from_od(0.0);
        let hi = JudgementWindows::from_od(10.0);
        assert_eq!(lo.n300, 64.0);
        assert_eq!(hi.n300, 34.0);
        assert!(lo.n300 > hi.n300);
        // OD=10: 50 窗口 121、miss 158 —— 仍为正值
        assert!(hi.n50 > 0.0 && hi.miss > 0.0);
    }

    #[test]
    fn override_applies_partially() {
        let base = JudgementWindows::from_od(8.0);
        let ov = WindowsOverride {
            max: Some(20.0),
            ..Default::default()
        };
        let w = ov.apply(base);
        assert_eq!(w.max, 20.0);
        assert_eq!(w.n300, 40.0); // 未覆盖保持 OD 公式
    }
}
