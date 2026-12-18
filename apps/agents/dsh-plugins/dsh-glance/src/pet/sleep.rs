//! 睡觉三段机纯状态机、选套与睡觉文本（dsh-pet `card/sleep-machine.ts`、`host/sleep.ts` 移植）。

use super::config::Animations;
use super::pickers::pick;
use serde::de::{self, Deserialize, Deserializer};
use serde::ser::{Serialize, Serializer};
use serde_json::{Map, Value};

/// 一套睡觉动作的三段名字。
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SleepSetNames {
    pub start: String,
    #[serde(rename = "loop")]
    pub loop_anim: String,
    pub end: String,
}

/// 睡觉叶子：`{"sleeping":true,"start":…,"loop":…,"end":…}` 或 `{"sleeping":false}`。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SleepState {
    Awake,
    Asleep(SleepSetNames),
}

impl Serialize for SleepState {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut map = Map::new();
        match self {
            Self::Awake => {
                map.insert("sleeping".to_owned(), Value::Bool(false));
            }
            Self::Asleep(names) => {
                map.insert("sleeping".to_owned(), Value::Bool(true));
                map.insert("start".to_owned(), Value::String(names.start.clone()));
                map.insert("loop".to_owned(), Value::String(names.loop_anim.clone()));
                map.insert("end".to_owned(), Value::String(names.end.clone()));
            }
        }
        Value::Object(map).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SleepState {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(serde::Deserialize)]
        struct Leaf {
            sleeping: Option<Value>,
            start: Option<Value>,
            #[serde(rename = "loop")]
            loop_anim: Option<Value>,
            end: Option<Value>,
        }
        let leaf = Leaf::deserialize(deserializer)?;
        match leaf.sleeping {
            Some(Value::Bool(false)) => Ok(Self::Awake),
            Some(Value::Bool(true)) => {
                let read = |value: Option<Value>, name: &str| -> Result<String, D::Error> {
                    match value {
                        Some(Value::String(text)) if !text.is_empty() => Ok(text),
                        _ => Err(de::Error::custom(format!("missing sleep {name}"))),
                    }
                };
                Ok(Self::Asleep(SleepSetNames {
                    start: read(leaf.start, "start")?,
                    loop_anim: read(leaf.loop_anim, "loop")?,
                    end: read(leaf.end, "end")?,
                }))
            }
            _ => Err(de::Error::custom("invalid sleeping value")),
        }
    }
}

/// 睡觉阶段：`start` 入睡过渡、`loop` 睡眠循环、`end` 醒来过渡。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SleepPhase {
    Start,
    Loop,
    End,
}

/// 睡觉状态机产出的命令。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SleepCmd {
    StopMotion,
    HideWork,
    Play { anim: String, once: bool },
}

/// `consume_ended` 的结果：是否由睡觉接管、要播哪一段、是否交回随机链。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SleepEnded {
    pub handled: bool,
    pub play: Option<SleepCmd>,
    pub hand_back_random: bool,
}

impl SleepEnded {
    fn not_handled() -> Self {
        Self {
            handled: false,
            play: None,
            hand_back_random: false,
        }
    }
}

/// 睡觉三段机（不依赖 GTK/宿主）。
#[derive(Clone, Debug, Default)]
pub struct SleepMachine {
    current: Option<(SleepSetNames, SleepPhase)>,
}

impl SleepMachine {
    /// 新建一台醒着的状态机。
    pub fn new() -> Self {
        Self::default()
    }

    /// 应用睡觉叶子：进睡先停走位、收工作气泡、播 `start`（once）；醒来按阶段处理。
    pub fn apply(&mut self, state: &SleepState) -> Vec<SleepCmd> {
        match state {
            SleepState::Asleep(names) => {
                if self.current.is_some() {
                    return Vec::new();
                }
                self.current = Some((names.clone(), SleepPhase::Start));
                vec![
                    SleepCmd::StopMotion,
                    SleepCmd::HideWork,
                    SleepCmd::Play {
                        anim: names.start.clone(),
                        once: true,
                    },
                ]
            }
            SleepState::Awake => match &self.current {
                None => Vec::new(),
                // 已在醒来过渡（或已经醒来）幂等
                Some((_, SleepPhase::End)) => Vec::new(),
                Some((_, SleepPhase::Start)) => {
                    self.current = None;
                    Vec::new()
                }
                Some((set, SleepPhase::Loop)) => {
                    let end = set.end.clone();
                    let names = set.clone();
                    self.current = Some((names, SleepPhase::End));
                    vec![SleepCmd::Play {
                        anim: end,
                        once: true,
                    }]
                }
            },
        }
    }

    /// 播完判定：Start → Loop，Loop 被顶掉后重新点名 loop，End 播完交回随机链。
    pub fn consume_ended(&mut self) -> SleepEnded {
        let Some((set, phase)) = self.current.clone() else {
            return SleepEnded::not_handled();
        };
        match phase {
            SleepPhase::Start | SleepPhase::Loop => {
                let loop_anim = set.loop_anim.clone();
                self.current = Some((set, SleepPhase::Loop));
                SleepEnded {
                    handled: true,
                    play: Some(SleepCmd::Play {
                        anim: loop_anim,
                        once: false,
                    }),
                    hand_back_random: false,
                }
            }
            SleepPhase::End => {
                self.current = None;
                SleepEnded {
                    handled: true,
                    play: None,
                    hand_back_random: true,
                }
            }
        }
    }

    /// 此刻是否在睡（含入睡与醒来两段过渡）。
    pub fn sleeping(&self) -> bool {
        self.current.is_some()
    }

    /// 当前阶段；醒着为 `None`。
    pub fn phase(&self) -> Option<SleepPhase> {
        self.current.as_ref().map(|(_, phase)| *phase)
    }
}

fn index_of(roll: f64, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let raw = (roll * len as f64).floor();
    if !raw.is_finite() || raw <= 0.0 {
        0
    } else if raw >= len as f64 {
        len - 1
    } else {
        raw as usize
    }
}

fn usable_names(value: &[String]) -> Vec<&String> {
    value.iter().filter(|name| !name.is_empty()).collect()
}

/// 从 `animations.sleep` 挑一套：可用套内三段各自随机（每套消耗 3 次随机数），
/// 最后再消耗第 4 次选出整套；不可用套跳过且不消耗随机数。
pub fn pick_sleep_names(
    animations: &Animations,
    rng: &mut dyn FnMut() -> f64,
) -> Option<SleepSetNames> {
    let sets = animations.sleep.as_deref().unwrap_or(&[]);
    let mut usable = Vec::new();
    for set in sets {
        let starts = usable_names(&set.start);
        let loops = usable_names(&set.loop_names);
        let ends = usable_names(&set.end);
        if starts.is_empty() || loops.is_empty() || ends.is_empty() {
            continue;
        }
        let start = starts[index_of(rng(), starts.len())].clone();
        let loop_anim = loops[index_of(rng(), loops.len())].clone();
        let end = ends[index_of(rng(), ends.len())].clone();
        usable.push(SleepSetNames {
            start,
            loop_anim,
            end,
        });
    }
    if usable.is_empty() {
        return None;
    }
    Some(usable[index_of(rng(), usable.len())].clone())
}

/// 从睡觉文本池随机挑一句；空池返回 `None`。
pub fn pick_sleep_text(pool: &[String], rng: &mut dyn FnMut() -> f64) -> Option<String> {
    pick(pool, None, rng).map(str::to_owned)
}

/// 本地 say 台词（睡觉开始/醒来/拒绝台词一律只弹气泡、不联动动画）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SleepSay {
    pub text: String,
    pub anim: bool,
}

/// 本地 `request_sleep` 的纯决策结果。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SleepStartOutcome {
    /// 已在睡（含过渡态）：幂等，不重播也不说话。
    AlreadySleeping,
    /// 没有可用 sleep 套：拒绝入睡。
    NoSleepAnimations,
    Started {
        names: SleepSetNames,
        say: Option<SleepSay>,
    },
}

/// 决定本地入睡请求是否执行、选哪套动作与开始台词（台词 anim 恒为 false）。
pub fn plan_sleep_start(
    animations: &Animations,
    start_texts: &[String],
    sleeping: bool,
    rng: &mut dyn FnMut() -> f64,
) -> SleepStartOutcome {
    if sleeping {
        return SleepStartOutcome::AlreadySleeping;
    }
    let Some(names) = pick_sleep_names(animations, rng) else {
        return SleepStartOutcome::NoSleepAnimations;
    };
    let say = pick_sleep_text(start_texts, rng).map(|text| SleepSay { text, anim: false });
    SleepStartOutcome::Started { names, say }
}

/// 本地 `request_wake` 的纯决策结果。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SleepWakePlan {
    /// 仅 Loop 阶段醒起时需要先停走位（纯状态机本身保持浏览器语义）。
    pub stop_walk: bool,
    pub say: Option<SleepSay>,
}

/// 决定唤醒时是否停走位与醒来台词（曾处于睡眠态才说；台词 anim 恒为 false）。
pub fn plan_sleep_wake(
    end_texts: &[String],
    phase: Option<SleepPhase>,
    was_sleeping: bool,
    rng: &mut dyn FnMut() -> f64,
) -> SleepWakePlan {
    SleepWakePlan {
        stop_walk: phase == Some(SleepPhase::Loop),
        say: if was_sleeping {
            pick_sleep_text(end_texts, rng).map(|text| SleepSay { text, anim: false })
        } else {
            None
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pet::config::SleepSet;

    fn names(start: &str, loop_anim: &str, end: &str) -> SleepSetNames {
        SleepSetNames {
            start: start.to_owned(),
            loop_anim: loop_anim.to_owned(),
            end: end.to_owned(),
        }
    }

    fn asleep_names() -> SleepSetNames {
        SleepSetNames {
            start: "睡觉-开始".to_owned(),
            loop_anim: "睡觉-循环".to_owned(),
            end: "睡觉-起来".to_owned(),
        }
    }

    #[test]
    fn sleep_state_serde_matches_the_leaf_shape() {
        let state = SleepState::Asleep(asleep_names());
        let value = serde_json::to_value(&state).unwrap();
        assert_eq!(
            value,
            serde_json::json!({"sleeping": true, "start": "睡觉-开始", "loop": "睡觉-循环", "end": "睡觉-起来"})
        );
        let parsed: SleepState = serde_json::from_value(value).unwrap();
        assert_eq!(parsed, state);

        let awake: SleepState =
            serde_json::from_value(serde_json::json!({"sleeping": false})).unwrap();
        assert_eq!(awake, SleepState::Awake);
        assert_eq!(
            serde_json::to_value(&awake).unwrap(),
            serde_json::json!({"sleeping": false})
        );

        // 缺任一非空段名 = 形状非法
        assert!(serde_json::from_value::<SleepState>(
            serde_json::json!({"sleeping": true, "start": "s", "loop": "l"})
        )
        .is_err());
        assert!(serde_json::from_value::<SleepState>(
            serde_json::json!({"sleeping": true, "start": "", "loop": "l", "end": "e"})
        )
        .is_err());
        assert!(
            serde_json::from_value::<SleepState>(serde_json::json!({"sleeping": "yes"})).is_err()
        );
    }

    #[test]
    fn enter_loop_wake_and_cancel_match_the_browser_machine() {
        let mut machine = SleepMachine::new();
        assert!(!machine.sleeping());
        assert_eq!(machine.phase(), None);

        let asleep = SleepState::Asleep(asleep_names());
        assert_eq!(
            machine.apply(&asleep),
            vec![
                SleepCmd::StopMotion,
                SleepCmd::HideWork,
                SleepCmd::Play {
                    anim: "睡觉-开始".to_owned(),
                    once: true
                }
            ]
        );
        assert!(machine.sleeping());
        assert_eq!(machine.phase(), Some(SleepPhase::Start));

        // 重复进睡不重置
        assert_eq!(machine.apply(&asleep), Vec::<SleepCmd>::new());

        let ended = machine.consume_ended();
        assert!(ended.handled);
        assert_eq!(
            ended.play,
            Some(SleepCmd::Play {
                anim: "睡觉-循环".to_owned(),
                once: false
            })
        );
        assert_eq!(machine.phase(), Some(SleepPhase::Loop));

        // 循环段被外来动画顶掉后 ended：重新点名 loop，而不是续播外来动画
        let ended = machine.consume_ended();
        assert!(ended.handled);
        assert_eq!(
            ended.play,
            Some(SleepCmd::Play {
                anim: "睡觉-循环".to_owned(),
                once: false
            })
        );

        // 醒来：播 end（once）
        let wake = machine.apply(&SleepState::Awake);
        assert_eq!(
            wake,
            vec![SleepCmd::Play {
                anim: "睡觉-起来".to_owned(),
                once: true
            }]
        );
        assert_eq!(machine.phase(), Some(SleepPhase::End));
        // End 中重复 wake 幂等
        assert!(machine.apply(&SleepState::Awake).is_empty());
        assert_eq!(machine.phase(), Some(SleepPhase::End));

        let ended = machine.consume_ended();
        assert!(ended.handled);
        assert!(ended.hand_back_random);
        assert_eq!(ended.play, None);
        assert!(!machine.sleeping());
        assert_eq!(machine.phase(), None);

        // 醒着时 consumeEnded 不接管
        let ended = machine.consume_ended();
        assert!(!ended.handled);
        assert_eq!(ended.play, None);
        assert!(!ended.hand_back_random);
    }

    #[test]
    fn waking_during_start_cancels_without_end_animation() {
        let mut machine = SleepMachine::new();
        let asleep = SleepState::Asleep(asleep_names());
        machine.apply(&asleep);
        assert!(machine.apply(&SleepState::Awake).is_empty());
        assert!(!machine.sleeping());
        assert_eq!(machine.phase(), None);
        assert!(!machine.consume_ended().handled);
    }

    #[test]
    fn pick_sleep_names_skips_unusable_sets_without_consuming_rolls() {
        let animations = Animations {
            sleep: Some(vec![
                SleepSet {
                    start: Vec::new(),
                    loop_names: vec!["L".to_owned()],
                    end: vec!["E".to_owned()],
                },
                SleepSet {
                    start: vec!["A1".to_owned(), "A2".to_owned()],
                    loop_names: vec!["L1".to_owned(), "L2".to_owned()],
                    end: vec!["E1".to_owned(), "E2".to_owned()],
                },
            ]),
            ..Animations::default()
        };
        // 不可用套不消耗随机数；可用套依次消耗 start/loop/end 三次，再消耗一次选套。
        let rolls = [0.9, 0.1, 0.9, 0.0];
        let mut index = 0;
        let mut rng = || {
            let value = rolls.get(index).copied().unwrap_or(0.0);
            index += 1;
            value
        };
        let picked = pick_sleep_names(&animations, &mut rng).unwrap();
        assert_eq!(
            picked,
            names("A2", "L1", "E2"),
            "段内顺序 start→loop→end，第四次才选套"
        );
        assert_eq!(index, 4);

        let two_sets = Animations {
            sleep: Some(vec![
                SleepSet {
                    start: vec!["蹲-开始".to_owned()],
                    loop_names: vec!["蹲-循环".to_owned()],
                    end: vec!["蹲-起来".to_owned()],
                },
                SleepSet {
                    start: vec!["趴-开始".to_owned()],
                    loop_names: vec!["趴-循环".to_owned()],
                    end: vec!["趴-起来".to_owned()],
                },
            ]),
            ..Animations::default()
        };
        let mut zero = || 0.0;
        assert_eq!(
            pick_sleep_names(&two_sets, &mut zero),
            Some(names("蹲-开始", "蹲-循环", "蹲-起来"))
        );
        let mut almost_one = || 0.99;
        assert_eq!(
            pick_sleep_names(&two_sets, &mut almost_one),
            Some(names("趴-开始", "趴-循环", "趴-起来"))
        );

        let empty = Animations::default();
        assert_eq!(pick_sleep_names(&empty, &mut zero), None);
        let partial = Animations {
            sleep: Some(vec![SleepSet {
                start: vec!["S".to_owned()],
                loop_names: vec!["L".to_owned()],
                end: Vec::new(),
            }]),
            ..Animations::default()
        };
        assert_eq!(pick_sleep_names(&partial, &mut zero), None);
    }

    #[test]
    fn plan_sleep_start_covers_idempotence_refusal_and_say_anim_false() {
        let animations = Animations {
            sleep: Some(vec![SleepSet {
                start: vec!["S".to_owned()],
                loop_names: vec!["L".to_owned()],
                end: vec!["E".to_owned()],
            }]),
            ..Animations::default()
        };
        let start_texts = vec!["好困".to_owned()];
        let mut rng = || 0.0;

        // 已睡：幂等返回，不消耗随机数、不说话。
        let mut consumed = 0;
        let mut counting_rng = || {
            consumed += 1;
            0.0
        };
        assert_eq!(
            plan_sleep_start(&animations, &start_texts, true, &mut counting_rng),
            SleepStartOutcome::AlreadySleeping
        );
        assert_eq!(consumed, 0);

        // 无可用 sleep 套：拒绝，不消耗文本随机数。
        let no_sleep = Animations::default();
        assert_eq!(
            plan_sleep_start(&no_sleep, &start_texts, false, &mut rng),
            SleepStartOutcome::NoSleepAnimations
        );
        let partial = Animations {
            sleep: Some(vec![SleepSet {
                start: vec!["S".to_owned()],
                loop_names: Vec::new(),
                end: vec!["E".to_owned()],
            }]),
            ..Animations::default()
        };
        assert_eq!(
            plan_sleep_start(&partial, &start_texts, false, &mut rng),
            SleepStartOutcome::NoSleepAnimations
        );

        // 正常入睡：给出三段名与 say(anim=false)；空台词池静默。
        assert_eq!(
            plan_sleep_start(&animations, &start_texts, false, &mut rng),
            SleepStartOutcome::Started {
                names: names("S", "L", "E"),
                say: Some(SleepSay {
                    text: "好困".to_owned(),
                    anim: false,
                }),
            }
        );
        assert_eq!(
            plan_sleep_start(&animations, &[], false, &mut rng),
            SleepStartOutcome::Started {
                names: names("S", "L", "E"),
                say: None,
            }
        );
    }

    #[test]
    fn plan_sleep_wake_handles_idempotence_phase_texts_and_say_anim_false() {
        let end_texts = vec!["醒了".to_owned()];
        let mut rng = || 0.0;
        // 醒着重复唤醒：幂等停顿走位，也不说醒来台词。
        assert_eq!(
            plan_sleep_wake(&end_texts, None, false, &mut rng),
            SleepWakePlan {
                stop_walk: false,
                say: None,
            }
        );
        // Start 取消入睡：不说 end 台词。
        assert_eq!(
            plan_sleep_wake(&end_texts, Some(SleepPhase::Start), true, &mut rng),
            SleepWakePlan {
                stop_walk: false,
                say: Some(SleepSay {
                    text: "醒了".to_owned(),
                    anim: false
                }),
            }
        );
        // Loop 醒来：停走位 + say(anim=false)。
        let plan = plan_sleep_wake(&end_texts, Some(SleepPhase::Loop), true, &mut rng);
        assert!(plan.stop_walk);
        assert_eq!(
            plan.say,
            Some(SleepSay {
                text: "醒了".to_owned(),
                anim: false
            })
        );
        // End 阶段重复唤醒幂等（不重复停走位，仍给台词由调用方 say）。
        let plan = plan_sleep_wake(&end_texts, Some(SleepPhase::End), true, &mut rng);
        assert!(!plan.stop_walk);
        assert!(plan.say.is_some());
        // 空台词池：静默。
        let plan = plan_sleep_wake(&[], Some(SleepPhase::Loop), true, &mut rng);
        assert!(plan.stop_walk);
        assert_eq!(plan.say, None);
    }

    #[test]
    fn pick_sleep_text_uses_pool_and_empty_returns_none() {
        let pool = vec!["A".to_owned(), "B".to_owned()];
        let mut rng = || 0.99;
        assert_eq!(pick_sleep_text(&pool, &mut rng), Some("B".to_owned()));
        assert_eq!(pick_sleep_text(&[], &mut rng), None);
    }
}
