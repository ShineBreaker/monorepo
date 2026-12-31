//! `/dev/rfkill` 写入与事件编码。
//!
//! Linux 用户态接口的事件结构是 8 字节 packed：`idx:u32`、`type:u8`、
//! `op:u8`、`soft:u8`、`hard:u8`。飞机模式用 `RFKILL_OP_CHANGE_ALL` 对全部
//! 设备切软阻塞，再联动 NetworkManager 的 `WirelessEnabled`。

use std::fs::OpenOptions;
use std::io::Write;

const RFKILL_EVENT_LEN: usize = 8;
const RFKILL_TYPE_ALL: u8 = 0;
const RFKILL_OP_CHANGE_ALL: u8 = 3;

/// 生成 `RFKILL_OP_CHANGE_ALL` 事件字节（`idx = 0`，作用于全部类型）。
pub fn change_all_event(soft_blocked: bool) -> [u8; RFKILL_EVENT_LEN] {
    let mut event = [0u8; RFKILL_EVENT_LEN];
    event[0..4].copy_from_slice(&0u32.to_ne_bytes());
    event[4] = RFKILL_TYPE_ALL;
    event[5] = RFKILL_OP_CHANGE_ALL;
    event[6] = u8::from(soft_blocked);
    event[7] = 0;
    event
}

/// 通过 `/dev/rfkill` 对全部无线设备切换软阻塞。
pub fn set_soft_block_all(blocked: bool) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).open("/dev/rfkill")?;
    file.write_all(&change_all_event(blocked))?;
    file.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_encodes_change_all_soft_block() {
        let event = change_all_event(true);
        assert_eq!(event[0..4], 0u32.to_ne_bytes());
        assert_eq!(event[4], RFKILL_TYPE_ALL);
        assert_eq!(event[5], RFKILL_OP_CHANGE_ALL);
        assert_eq!(event[6], 1);
        assert_eq!(event[7], 0);

        let unblock = change_all_event(false);
        assert_eq!(unblock[6], 0);
        assert_eq!(unblock.len(), RFKILL_EVENT_LEN);
    }
}
