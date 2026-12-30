//! Lock 键指示灯域：启动时一次性发现 LED 路径，仅在存在订阅者时轮询 sysfs。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nosd_protocol::Value;

use crate::hub::{SharedHub, TopicEvent};

use super::{wait_shutdown, TopicState, TOPIC_LOCKKEYS};

const POLL_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockKeyPaths {
    pub capslock: Vec<PathBuf>,
    pub numlock: Vec<PathBuf>,
    pub scrolllock: Vec<PathBuf>,
}

impl LockKeyPaths {
    pub fn is_empty(&self) -> bool {
        self.capslock.is_empty() && self.numlock.is_empty() && self.scrolllock.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LockKeyState {
    pub available: bool,
    pub caps_lock: bool,
    pub num_lock: bool,
    pub scroll_lock: bool,
}

impl LockKeyState {
    pub fn to_value(self) -> Value {
        Value::object([
            ("available", Value::Bool(self.available)),
            ("capsLock", Value::Bool(self.caps_lock)),
            ("numLock", Value::Bool(self.num_lock)),
            ("scrollLock", Value::Bool(self.scroll_lock)),
        ])
    }
}

fn parse_led_on(text: &str) -> Option<bool> {
    let trimmed = text.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<u64>().ok().map(|value| value != 0)
}

fn kind_on(paths: &[PathBuf], previous: bool) -> bool {
    if paths.is_empty() {
        return false;
    }
    let mut any_valid = false;
    let mut on = false;
    for path in paths {
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        if let Some(value) = parse_led_on(&text) {
            any_valid = true;
            on |= value;
        }
    }
    if any_valid {
        on
    } else {
        previous
    }
}

/// 一次性发现 `<sys_root>/class/leds/*::capslock|numlock|scrolllock/brightness`。
pub fn discover(sys_root: &Path) -> LockKeyPaths {
    let mut paths = LockKeyPaths::default();
    let Ok(entries) = fs::read_dir(sys_root.join("class/leds")) else {
        return paths;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let Some((_, kind)) = name.rsplit_once("::") else {
            continue;
        };
        let brightness = path.join("brightness");
        if !brightness.is_file() {
            continue;
        }
        match kind {
            "capslock" => paths.capslock.push(brightness),
            "numlock" => paths.numlock.push(brightness),
            "scrolllock" => paths.scrolllock.push(brightness),
            _ => {}
        }
    }
    paths.capslock.sort();
    paths.numlock.sort();
    paths.scrolllock.sort();
    paths
}

/// 读取缓存路径；全部读取失败时保留上次状态（与 QML 实现一致）。
pub fn read_state(paths: &LockKeyPaths, previous: &LockKeyState) -> LockKeyState {
    LockKeyState {
        available: !paths.is_empty(),
        caps_lock: kind_on(&paths.capslock, previous.caps_lock),
        num_lock: kind_on(&paths.numlock, previous.num_lock),
        scroll_lock: kind_on(&paths.scrolllock, previous.scroll_lock),
    }
}

pub fn start(
    hub: &SharedHub,
    options: &super::HardwareOptions,
    runtime: Option<tokio::runtime::Handle>,
    shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let paths = discover(&options.sys_root);
    let initial = read_state(&paths, &LockKeyState::default());
    let mut topic = TopicState::new(hub, TOPIC_LOCKKEYS);
    topic.update(initial.to_value());

    if paths.is_empty() {
        return;
    }
    let Some(runtime) = runtime else {
        return;
    };

    let lifecycle = hub.subscribe_lifecycle();
    let initial_active = hub.subscription_count(TOPIC_LOCKKEYS) > 0;
    let (activation_tx, mut activation_rx) = tokio::sync::mpsc::unbounded_channel::<bool>();

    let _ = std::thread::Builder::new()
        .name("nosd-lockkeys-lifecycle".to_owned())
        .spawn(move || {
            while let Ok(event) = lifecycle.recv() {
                let active = match event {
                    TopicEvent::Activated(topic) if topic == TOPIC_LOCKKEYS => true,
                    TopicEvent::Deactivated(topic) if topic == TOPIC_LOCKKEYS => false,
                    _ => continue,
                };
                if activation_tx.send(active).is_err() {
                    break;
                }
            }
        });

    runtime.spawn(async move {
        let mut shutdown = shutdown;
        let mut state = initial;
        let mut active = initial_active;
        loop {
            if !active {
                let next = tokio::select! {
                    _ = wait_shutdown(&mut shutdown) => return,
                    event = activation_rx.recv() => event,
                };
                match next {
                    Some(value) => {
                        active = value;
                        continue;
                    }
                    None => return,
                }
            }

            let mut ticker = tokio::time::interval(POLL_INTERVAL);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = wait_shutdown(&mut shutdown) => return,
                    event = activation_rx.recv() => {
                        match event {
                            Some(value) => {
                                if !value {
                                    active = false;
                                    break;
                                }
                            }
                            None => return,
                        }
                    }
                    _ = ticker.tick() => {
                        let next = read_state(&paths, &state);
                        if next != state {
                            state = next;
                            topic.update(state.to_value());
                        }
                    }
                }
            }
        }
    });
}
