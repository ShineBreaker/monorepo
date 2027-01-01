//! 计分与 ACC（计划 §3.5）：标准 ACC（320 分制）+ 简化 ScoreV2 + 最小血条。
//! 完整 ScoreV1 留 `trait Scorer` 扩展位（v1.1+）。

use super::windows::Judgement;

/// 计分状态：判定计数、ACC、连击、血条。
#[derive(Debug, Clone, Default)]
pub struct ScoreState {
    pub n_max: u64,
    pub n_300: u64,
    pub n_200: u64,
    pub n_100: u64,
    pub n_50: u64,
    pub n_miss: u64,
    pub combo: u64,
    pub max_combo: u64,
    /// 0.0..=1.0
    pub hp: f64,
    /// 命中偏差统计（offset 校准用）：每次 Hit 记录 `judge_time - note_time`
    /// （即玩家按键相对音符的实际偏差，含当前 audio_offset）。均值 ≈ 0 即最优。
    pub hit_dev_sum: f64,
    pub hit_dev_count: u64,
}

impl ScoreState {
    pub fn new() -> Self {
        Self {
            hp: 1.0,
            ..Default::default()
        }
    }

    pub fn total_judgements(&self) -> u64 {
        self.n_max + self.n_300 + self.n_200 + self.n_100 + self.n_50 + self.n_miss
    }

    /// 标准 ACC：sum(分值) / (total * 320)。无判定时为 1.0。
    pub fn acc(&self) -> f64 {
        let total = self.total_judgements();
        if total == 0 {
            return 1.0;
        }
        let sum = self.n_max * 320
            + self.n_300 * 300
            + self.n_200 * 200
            + self.n_100 * 100
            + self.n_50 * 50;
        sum as f64 / (total as f64 * 320.0)
    }

    /// 简化 ScoreV2 = round(acc * 1_000_000)。
    pub fn score_v2(&self) -> u64 {
        (self.acc() * 1_000_000.0).round() as u64
    }

    /// SS 条件（autoplay 回归用）：acc == 100% 且全 MAX。
    #[cfg(test)]
    pub fn is_ss(&self) -> bool {
        self.n_miss == 0
            && self.n_50 == 0
            && self.n_100 == 0
            && self.n_200 == 0
            && self.n_300 == 0
            && self.total_judgements() > 0
    }

    /// 记录一次命中偏差（ms，offset 校准用；Miss/空击不记）。
    pub fn record_dev(&mut self, dev_ms: f64) {
        self.hit_dev_sum += dev_ms;
        self.hit_dev_count += 1;
    }

    /// 平均命中偏差（含当前 audio_offset）；无命中为 None。
    pub fn hit_dev_mean(&self) -> Option<f64> {
        (self.hit_dev_count > 0).then_some(self.hit_dev_sum / self.hit_dev_count as f64)
    }

    /// 记录一次判定（M3 接入 Judge）。
    /// `breaks_combo`：Miss 断连击（空击不破连击、不扣血，计划 §9 第 3 条）。
    /// 血条：Miss 扣 0.08、命中回 0.01，clamp 0..=1（M4 用 HP 曲线校准）。
    pub fn record(&mut self, j: Judgement, breaks_combo: bool) {
        match j {
            Judgement::Max => self.n_max += 1,
            Judgement::Perfect300 => self.n_300 += 1,
            Judgement::Good200 => self.n_200 += 1,
            Judgement::Ok100 => self.n_100 += 1,
            Judgement::Meh50 => self.n_50 += 1,
            Judgement::Miss => self.n_miss += 1,
        }
        if breaks_combo {
            self.combo = 0;
        } else {
            self.combo += 1;
            self.max_combo = self.max_combo.max(self.combo);
        }
        // 血条：Miss 扣血，其余回血（查表常数，M4 校准）
        match j {
            Judgement::Miss => self.hp = (self.hp - 0.08).clamp(0.0, 1.0),
            _ => self.hp = (self.hp + 0.01).clamp(0.0, 1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acc_formula_matches_osu() {
        let mut s = ScoreState::new();
        // 1 MAX + 1 300 → (320+300)/(2*320) = 620/640
        s.n_max = 1;
        s.n_300 = 1;
        assert!((s.acc() - 620.0 / 640.0).abs() < 1e-12);
        assert_eq!(s.score_v2(), 968_750);
    }

    #[test]
    fn ln_counts_twice() {
        // LN 头 MAX + 尾 MAX = 2 次 MAX 判定
        let mut s = ScoreState::new();
        s.n_max = 2;
        assert_eq!(s.acc(), 1.0);
        assert!(s.is_ss());
    }

    #[test]
    fn ss_requires_all_max() {
        let mut s = ScoreState::new();
        s.n_max = 1;
        s.n_300 = 1;
        assert!(!s.is_ss());
    }

    #[test]
    fn empty_is_not_ss() {
        assert!(!ScoreState::new().is_ss());
    }
}
