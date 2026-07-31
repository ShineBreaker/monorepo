//! hitsound 触发（计划 §3.7）：游戏线程 → 音频回调的 SPSC 命令。
//! 样本表 `Vec<Arc<[f32]>>` 在回调启动前填好、运行期只读（REVIEW P1-8）。

/// 触发命令：由游戏线程入队，音频回调线程非阻塞 pop。
#[derive(Debug, Clone, Copy)]
pub struct Trigger {
    pub sample_id: u32,
    pub volume: f32,
}

/// 从铺面目录加载样本表；失败返回带上下文错误（v1.0：样本存在则播，否则静默）。
pub fn load_samples(
    chart_dir: &std::path::Path,
) -> Result<Vec<std::sync::Arc<[f32]>>, anyhow::Error> {
    let _ = chart_dir;
    todo!("M4: hitsound 样本加载")
}
