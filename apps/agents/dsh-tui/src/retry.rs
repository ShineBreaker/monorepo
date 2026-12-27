//! DSH 侧重试参数的单一事实源；`config.rs` 按这里的常量校验 `[dsh].retry_*`。
//!
//! 重连节奏由 TUI 原生桥与 DS-Bot 桥各自驱动；本模块只保留共用的固定参数与测试。

pub const MAX_RETRIES: usize = 5;
pub const RETRY_STEP_SECS: u64 = 5;

#[cfg(test)]
mod tests {
    use super::{MAX_RETRIES, RETRY_STEP_SECS};

    #[test]
    fn retry_parameters_are_fixed() {
        assert_eq!(MAX_RETRIES, 5);
        assert_eq!(RETRY_STEP_SECS, 5);
    }
}
