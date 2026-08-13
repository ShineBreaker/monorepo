//! 回放（计划 §2.3 replay.rs）：录制/回放 `InputEvent` 流，落盘 `.tmr`。
//! 文件存「原始 song_time」，offset 在 Judge 侧加（§9 第 4 条）。
//!
//! `.tmr` 格式（JSON lines）：
//! ```text
//! #chart:<.osu 路径>
//! {"song_time_ms":1000.0,"lane":0,"kind":"Down"}
//! ...
//! ```

use std::io::{BufRead, BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::chart::parser::parse_chart;
use crate::input::InputEvent;
use crate::judge::{Judge, JudgeEvent};

/// 录制器：收集进入判定管线的全部事件（真人 + autoplay）。
#[derive(Debug, Default)]
pub struct Recorder {
    events: Vec<InputEvent>,
    chart_path: Option<PathBuf>,
}

impl Recorder {
    pub fn new() -> Self {
        Self {
            events: Vec::new(),
            chart_path: None,
        }
    }

    /// 关联铺面路径（保存 .tmr 时写入头部，供回放加载）。
    pub fn set_chart(&mut self, chart_path: PathBuf) {
        self.chart_path = Some(chart_path);
    }

    /// 记录一个进入 Judge 的事件（在合并排序之后调用，保证时序与判定一致）。
    pub fn record(&mut self, ev: InputEvent) {
        self.events.push(ev);
    }

    /// 已记录事件数（诊断用）。
    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// 落盘 .tmr（JSON lines，便于 diff 调试）。
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        let mut f = BufWriter::new(
            std::fs::File::create(path)
                .with_context(|| format!("创建 .tmr 失败: {}", path.display()))?,
        );
        if let Some(cp) = &self.chart_path {
            writeln!(f, "#chart:{}", cp.display())?;
        }
        for ev in &self.events {
            let line = serde_json::to_string(ev).context("序列化 InputEvent 失败")?;
            writeln!(f, "{line}")?;
        }
        f.flush()?;
        tracing::info!(path = %path.display(), events = self.events.len(), ".tmr 已保存");
        Ok(())
    }
}

/// 读取 .tmr：返回 (chart 路径 Option, 事件列表)。
pub fn load(path: &Path) -> Result<(Option<PathBuf>, Vec<InputEvent>)> {
    let file =
        std::fs::File::open(path).with_context(|| format!("打开 .tmr 失败: {}", path.display()))?;
    let reader = std::io::BufReader::new(file);
    let mut chart_path = None;
    let mut events = Vec::new();
    for line in reader.lines() {
        let line = line.context("读取 .tmr 行失败")?;
        if let Some(rest) = line.strip_prefix("#chart:") {
            chart_path = Some(PathBuf::from(rest.trim()));
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        let ev: InputEvent = serde_json::from_str(&line).context("解析 .tmr 事件失败")?;
        events.push(ev);
    }
    Ok((chart_path, events))
}

/// 回放 .tmr：加载铺面 → 同一判定管线按事件时间推进（无头，确定性）。
/// 输出结算与判定计数（两次回放应 bit-identical：确定性输入+确定性引擎）。
pub fn run(file: PathBuf) -> Result<()> {
    let (chart_path, events) = load(&file)?;
    let chart_path =
        chart_path.ok_or_else(|| anyhow::anyhow!(".tmr 缺少 #chart: 头部（无法定位铺面）"))?;
    let chart = parse_chart(&chart_path).context("解析铺面失败")?;
    println!(
        "回放 {}: {} 事件, 铺面 {} - {} [{}] ({}K)",
        file.display(),
        events.len(),
        chart.meta.artist,
        chart.meta.title,
        chart.meta.version,
        chart.key_count
    );

    let mut judge = Judge::new(chart.key_count, chart.od, None, 0.0);
    judge.load_chart(&chart.notes);
    let mut cursor = 0usize;
    let end_time = chart
        .notes
        .iter()
        .map(|n| match n.kind {
            crate::chart::model::NoteKind::Hold { end_time } => end_time,
            _ => n.time,
        })
        .fold(0.0, f64::max);
    // 0.5ms 步进模拟帧循环（确定性）
    let mut t = -2000.0f64;
    let mut judgements: Vec<JudgeEvent> = Vec::new();
    while t <= end_time + 3000.0 {
        for ev in crate::autoplay::due(&events, &mut cursor, t, 0.0) {
            if let Some(je) = judge.handle_event(*ev, 0.0) {
                judgements.push(je);
            }
        }
        for je in judge.miss_scan(t) {
            judgements.push(je);
        }
        t += 0.5;
    }
    let s = judge.score();
    println!(
        "回放结算: ACC {:.2}%  分数 {}  MAX {}  300 {}  200 {}  100 {}  50 {}  MISS {}  combo {}/{}  判定序列 {} 条",
        s.acc() * 100.0,
        s.score_v2(),
        s.n_max,
        s.n_300,
        s.n_200,
        s.n_100,
        s.n_50,
        s.n_miss,
        s.combo,
        s.max_combo,
        judgements.len(),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::KeyEdge;

    #[test]
    fn recorder_roundtrip_json() {
        let mut r = Recorder::new();
        r.set_chart(PathBuf::from("/tmp/foo.osu"));
        r.record(InputEvent::new(1000.0, 0, KeyEdge::Down));
        r.record(InputEvent::new(1001.0, 0, KeyEdge::Up));
        let path = std::env::temp_dir().join(format!("tm-replay-{}.tmr", std::process::id()));
        r.save(&path).unwrap();
        let (cp, events) = load(&path).unwrap();
        std::fs::remove_file(&path).ok();
        assert_eq!(cp, Some(PathBuf::from("/tmp/foo.osu")));
        assert_eq!(events.len(), 2);
        assert_eq!(events[0], InputEvent::new(1000.0, 0, KeyEdge::Down));
        assert_eq!(events[1], InputEvent::new(1001.0, 0, KeyEdge::Up));
    }
}
