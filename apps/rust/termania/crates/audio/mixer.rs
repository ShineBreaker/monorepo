//! 32-voice 混音池（计划 §3.7 mixer.rs）：回调内 copy + 加法 + 饱和。
//! voice 槽只由音频回调线程读写；游戏线程只发 `Trigger`（REVIEW P1-8）。

use std::sync::Arc;

use ringbuf::{traits::*, HeapCons};

use super::hitsound::Trigger;

/// 单个 voice 槽：样本引用 + 播放位置 + 音量。
#[derive(Debug, Clone)]
pub struct Voice {
    pub buf: Arc<[f32]>,
    pub pos: usize,
    pub active: bool,
    pub volume: f32,
}

impl Voice {
    fn idle() -> Self {
        Self {
            buf: Arc::from([]),
            pos: 0,
            active: false,
            volume: 1.0,
        }
    }
}

/// 混音器：预分配 32 voice；回调线程独占。
pub struct Mixer {
    voices: Vec<Voice>,
    /// 样本表（回调启动前 `set_bank` 填好，运行期只读）
    bank: Arc<Vec<Arc<[f32]>>>,
    /// 触发队列（游戏线程生产、回调消费）
    trigger_rx: HeapCons<Trigger>,
    /// 最近触发延迟（ns，HUD/F3 显示用；回调写、主线程读）。
    /// 用 Arc 句柄共享：主线程渲染读取**不锁 mixer**（消除与回调的每帧锁竞争）。
    pub last_trigger_delay_ns: Arc<std::sync::atomic::AtomicU64>,
    /// 触发计数（诊断）
    pub triggers_served: std::sync::atomic::AtomicU64,
}

impl Mixer {
    pub fn new(trigger_rx: HeapCons<Trigger>) -> Self {
        Self {
            voices: (0..32).map(|_| Voice::idle()).collect(),
            bank: Arc::new(Vec::new()),
            trigger_rx,
            last_trigger_delay_ns: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            triggers_served: std::sync::atomic::AtomicU64::new(0),
        }
    }

    /// 外部（主线程）克隆延迟句柄：读延迟不锁 mixer（渲染每帧调用）。
    pub fn delay_handle(&self) -> Arc<std::sync::atomic::AtomicU64> {
        Arc::clone(&self.last_trigger_delay_ns)
    }

    /// 设置样本表（回调启动前；运行期不再改动）。
    pub fn set_bank(&mut self, bank: Arc<Vec<Arc<[f32]>>>) {
        self.bank = bank;
    }

    /// 混音一帧块：`out` 为交错立体声目标缓冲（长度 = frames * 2），
    /// 音乐已写入；本函数把活跃 voice **加法**混入并饱和到 [-1, 1]。
    /// 回调内零分配、零锁（触发队列为非阻塞 SPSC pop；vDSO clock_gettime）。
    pub fn mix(&mut self, out: &mut [f32], frames: usize) {
        // 消费触发命令 → 占空闲 voice
        let now_ns = mono_now_ns();
        while let Some(t) = self.trigger_rx.try_pop() {
            let delay = now_ns.saturating_sub(t.wall_ns);
            self.last_trigger_delay_ns
                .store(delay, std::sync::atomic::Ordering::Relaxed);
            if let Some(slot) = self.voices.iter_mut().find(|v| !v.active) {
                if let Some(buf) = self.bank.get(t.sample_id as usize).cloned() {
                    slot.buf = buf;
                    slot.pos = 0;
                    slot.active = true;
                    slot.volume = t.volume.clamp(0.0, 1.0);
                    self.triggers_served
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            } else {
                tracing::debug!("hitsound voice 池已满，丢弃触发");
            }
        }

        // 加法混音（交错立体声）
        for voice in self.voices.iter_mut() {
            if !voice.active {
                continue;
            }
            let buf = &voice.buf;
            let vol = voice.volume;
            let mut pos = voice.pos;
            let mut finished = false;
            for f in 0..frames {
                for c in 0..2 {
                    let src = pos.saturating_mul(2) + c;
                    let dst = f * 2 + c;
                    if src < buf.len() {
                        out[dst] += buf[src] * vol;
                    } else {
                        finished = true;
                    }
                }
                pos += 1;
            }
            if finished || pos >= buf.len() / 2 {
                voice.active = false;
            } else {
                voice.pos = pos;
            }
        }

        // 饱和（计划 §3.7）
        for s in out.iter_mut() {
            *s = s.clamp(-1.0, 1.0);
        }
    }
}

/// 单调时钟纳秒（vDSO，回调内可调用）。
fn mono_now_ns() -> u64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe {
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts);
    }
    ts.tv_sec as u64 * 1_000_000_000 + ts.tv_nsec as u64
}

impl Default for Mixer {
    fn default() -> Self {
        let (_, rx) = ringbuf::HeapRb::<Trigger>::new(64).split();
        Self::new(rx)
    }
}

impl std::fmt::Debug for Mixer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mixer")
            .field("voices", &self.voices)
            .field("bank_len", &self.bank.len())
            .field("triggers_served", &self.triggers_served)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ringbuf::HeapRb;

    fn sample(frames: usize, value: f32) -> Arc<[f32]> {
        let mut v = Vec::with_capacity(frames * 2);
        for _ in 0..frames {
            v.push(value);
            v.push(value);
        }
        Arc::from(v)
    }

    #[test]
    fn mix_adds_and_saturates() {
        let (mut tx, rx) = HeapRb::<Trigger>::new(64).split();
        let mut m = Mixer::new(rx);
        let bank = Arc::new(vec![sample(4, 0.6)]);
        m.set_bank(Arc::clone(&bank));
        // 触发 2 次同一样本：0.6 + 0.6 = 1.2 → 饱和 1.0
        tx.try_push(Trigger {
            sample_id: 0,
            volume: 1.0,
            wall_ns: mono_now_ns(),
        })
        .unwrap();
        tx.try_push(Trigger {
            sample_id: 0,
            volume: 1.0,
            wall_ns: mono_now_ns(),
        })
        .unwrap();
        let mut out = [0.0f32; 8];
        m.mix(&mut out, 4);
        assert_eq!(out, [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(
            m.triggers_served.load(std::sync::atomic::Ordering::Relaxed),
            2
        );
        // 触发延迟已记录
        assert!(
            m.last_trigger_delay_ns
                .load(std::sync::atomic::Ordering::Relaxed)
                < 1_000_000_000
        );
    }

    #[test]
    fn voice_stops_at_end() {
        let (mut tx, rx) = HeapRb::<Trigger>::new(64).split();
        let mut m = Mixer::new(rx);
        let bank = Arc::new(vec![sample(2, 0.5)]);
        m.set_bank(bank);
        tx.try_push(Trigger {
            sample_id: 0,
            volume: 0.5,
            wall_ns: 0,
        })
        .unwrap();
        let mut out = [0.0f32; 8];
        m.mix(&mut out, 2);
        assert_eq!(out[0], 0.25);
        assert_eq!(out[2], 0.25);
        // 样本 2 帧已放完 → voice 结束；第二块静音
        let mut out2 = [0.0f32; 8];
        m.mix(&mut out2, 2);
        assert_eq!(out2, [0.0; 8]);
    }

    #[test]
    fn unknown_sample_id_silent() {
        let (mut tx, rx) = HeapRb::<Trigger>::new(64).split();
        let mut m = Mixer::new(rx);
        m.set_bank(Arc::new(vec![sample(2, 0.5)]));
        tx.try_push(Trigger {
            sample_id: 99,
            volume: 1.0,
            wall_ns: 0,
        })
        .unwrap();
        let mut out = [0.0f32; 8];
        m.mix(&mut out, 2);
        assert_eq!(out, [0.0; 8]);
    }
}
