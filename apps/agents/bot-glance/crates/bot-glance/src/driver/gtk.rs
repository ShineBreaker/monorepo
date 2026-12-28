//! 把驱动动作与快照接到真实 GTK 桌宠 / 徽章。
//!
//! 驱动服务跑在独立线程上，GTK 只能在主线程用：这里用 `glib::MainContext::invoke` 把动作
//! 排到主循环，并带上限等待结果，让服务端能如实回 `ok` / 错误。没有桌面伴侣（headless、
//! 已退出）时返回 [`ErrorCode::NoPet`]，绝不假装成功。

use crate::backend_runtime::{compact_bubble_text, pet_reaction_behavior, PetReactionBehavior};
use crate::driver::host::{DriverEffect, DriverFacts, DriverHost, EffectOutcome, PetFacts};
use crate::driver::protocol::{ErrorCode, ProtocolError, WorkStatusRequest};
use crate::pet::bubble::LocalSay;
use crate::pet::{PetAnimOutcome, PetWorld};
use bot_glance_core::backend::{BackendId, BotEvent, BotRunState};
use std::sync::mpsc;
use std::time::Duration;

/// 等待 GTK 主循环应答的上限；超过就报 `host_timeout`，不无限挂住连接。
const GTK_TIMEOUT: Duration = Duration::from_secs(2);

/// 应用层宿主：动作在 GTK 主线程执行。
pub struct GtkHost {
    context: gtk4::glib::MainContext,
}

impl Default for GtkHost {
    fn default() -> Self {
        Self::new()
    }
}

impl GtkHost {
    pub fn new() -> Self {
        Self {
            context: gtk4::glib::MainContext::default(),
        }
    }

    fn on_gtk<R, F>(&self, work: F) -> Result<R, ProtocolError>
    where
        R: Send + 'static,
        F: FnOnce() -> R + Send + 'static,
    {
        // 调用方已经在 GTK 主线程上时（例如用户拖拽触发的锁撤销要推一条 `state` 事件）直接就地
        // 执行：排到主循环再等会让主循环等自己，永远等不到。
        if self.context.is_owner() {
            return Ok(work());
        }
        let (sender, receiver) = mpsc::channel();
        self.context.invoke(move || {
            let _ = sender.send(work());
        });
        receiver
            .recv_timeout(GTK_TIMEOUT)
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => ProtocolError::new(
                    ErrorCode::HostTimeout,
                    "the desktop companion did not answer in time",
                ),
                mpsc::RecvTimeoutError::Disconnected => ProtocolError::new(
                    ErrorCode::HostUnavailable,
                    "the desktop companion is not running",
                ),
            })
    }
}

impl DriverHost for GtkHost {
    fn apply(&self, effect: &DriverEffect) -> Result<EffectOutcome, ProtocolError> {
        let effect = effect.clone();
        self.on_gtk(move || apply_on_gtk(&effect))?
    }

    fn facts(&self) -> DriverFacts {
        self.on_gtk(facts_on_gtk).unwrap_or_else(|_| DriverFacts {
            companion: "none".to_owned(),
            pets: Vec::new(),
            work_state: None,
        })
    }
}

/// GTK 主线程上执行一个动作。
fn apply_on_gtk(effect: &DriverEffect) -> Result<EffectOutcome, ProtocolError> {
    let Some(companion) = crate::companion() else {
        return Err(no_companion());
    };
    match companion {
        crate::Companion::Pet(world) => apply_pet(&world, effect),
        crate::Companion::Badge(widget) => apply_badge(&widget, effect),
    }
}

/// GTK 主线程上读取当前可见事实。
fn facts_on_gtk() -> DriverFacts {
    let Some(companion) = crate::companion() else {
        return DriverFacts {
            companion: "none".to_owned(),
            pets: Vec::new(),
            work_state: None,
        };
    };
    match companion {
        crate::Companion::Pet(world) => DriverFacts {
            companion: "pet".to_owned(),
            pets: world
                .driver_facts()
                .into_iter()
                .map(|facts| PetFacts {
                    id: facts.id,
                    sleeping: facts.sleeping,
                    position: facts.position,
                    animation: facts.animation,
                    bubble_text: facts.bubble_text,
                    bubble_image: facts.bubble_image,
                    work_bubble: facts.work_bubble,
                })
                .collect(),
            work_state: world.current_work_state().map(str::to_owned),
        },
        crate::Companion::Badge(_) => DriverFacts {
            companion: "badge".to_owned(),
            pets: Vec::new(),
            work_state: None,
        },
    }
}

fn no_companion() -> ProtocolError {
    ProtocolError::new(ErrorCode::NoPet, "no desktop companion is running")
}

fn unknown_animation(name: &str) -> ProtocolError {
    ProtocolError::new(
        ErrorCode::UnknownAnimation,
        format!("animation {name:?} is not available in this pet pack"),
    )
}

fn apply_pet(
    world: &std::rc::Rc<PetWorld>,
    effect: &DriverEffect,
) -> Result<EffectOutcome, ProtocolError> {
    if let DriverEffect::WorkStatus(work) = effect {
        crate::handle_bot_event(work_event(work));
        // 状态事件只把档位切过去；协议里的 `task` 是这一轮的任务文案，直接钉到可见气泡，
        // 不让它只停在事件的 summary 里等台词轮换。
        if let Some(task) = work.task.as_deref() {
            if work.state.is_some() && !world.set_bot_work_task(task) {
                log::debug!(
                    "driver: work task could not be pinned to the bubble (no active work state)"
                );
            }
        }
        return Ok(EffectOutcome::default());
    }
    let pet = world.first_pet_id().ok_or_else(no_companion)?;
    let outcome = |pet: &str| EffectOutcome::pet(pet.to_owned());
    match effect {
        DriverEffect::Say {
            text,
            image,
            duration_ms,
            anim,
        } => {
            // 与后端 `PetAction::Say` 同一套气泡压缩规则，超长文本压到 72 字以内。
            let text = compact_bubble_text(text, 72);
            let say = LocalSay {
                text,
                image: image.clone(),
                url: None,
                duration: *duration_ms,
                anim: Some(*anim),
            };
            if !world.say(&pet, &say) {
                return Err(no_companion());
            }
            Ok(EffectOutcome {
                image: image.clone(),
                ..outcome(&pet)
            })
        }
        DriverEffect::Notify { title, text, .. } => {
            if !world.show_toast(title, text) {
                return Err(no_companion());
            }
            Ok(EffectOutcome::default())
        }
        DriverEffect::Express { reaction } => match pet_reaction_behavior(reaction) {
            PetReactionBehavior::Sleep => {
                if world.request_sleep(&pet) {
                    Ok(EffectOutcome {
                        sleeping: Some(true),
                        ..outcome(&pet)
                    })
                } else {
                    Err(ProtocolError::new(
                        ErrorCode::NoSleepAnimations,
                        "this pet has no usable sleep animation set",
                    ))
                }
            }
            PetReactionBehavior::PlayOnce(anim) => match world.play_anim(&pet, &anim, true) {
                PetAnimOutcome::Played => Ok(EffectOutcome {
                    animation: Some(anim),
                    ..outcome(&pet)
                }),
                PetAnimOutcome::UnknownPet => Err(no_companion()),
                PetAnimOutcome::UnknownAnimation => Err(unknown_animation(&anim)),
            },
        },
        DriverEffect::PlayAnim { name, once } => match world.play_anim(&pet, name, *once) {
            PetAnimOutcome::Played => Ok(EffectOutcome {
                animation: Some(name.clone()),
                ..outcome(&pet)
            }),
            PetAnimOutcome::UnknownPet => Err(no_companion()),
            PetAnimOutcome::UnknownAnimation => Err(unknown_animation(name)),
        },
        DriverEffect::Sleep => {
            if world.request_sleep(&pet) {
                Ok(EffectOutcome {
                    sleeping: Some(true),
                    ..outcome(&pet)
                })
            } else {
                Err(ProtocolError::new(
                    ErrorCode::NoSleepAnimations,
                    "this pet has no usable sleep animation set",
                ))
            }
        }
        DriverEffect::Wake => {
            world.request_wake(&pet);
            Ok(EffectOutcome {
                sleeping: Some(false),
                ..outcome(&pet)
            })
        }
        DriverEffect::SetPosition { x, y } => {
            let position = world.place_pet_at(&pet, *x, *y).ok_or_else(no_companion)?;
            Ok(EffectOutcome {
                position: Some(position),
                ..outcome(&pet)
            })
        }
        DriverEffect::Throw { vx, vy } => {
            if !world.throw_pet(&pet, *vx, *vy) {
                return Err(no_companion());
            }
            Ok(outcome(&pet))
        }
        DriverEffect::WorkStatus(_) => unreachable!("handled above"),
    }
}

/// 徽章形态只有气泡、提醒条与工作状态；桌宠独有的动作报 `no_pet`。
fn apply_badge(
    widget: &std::rc::Rc<crate::widget::Widget>,
    effect: &DriverEffect,
) -> Result<EffectOutcome, ProtocolError> {
    match effect {
        DriverEffect::Say { text, .. } => {
            widget.announce(&compact_bubble_text(text, 72));
            Ok(EffectOutcome::default())
        }
        DriverEffect::Notify { title, text, .. } => {
            widget.show_hint(title, text);
            Ok(EffectOutcome::default())
        }
        DriverEffect::WorkStatus(work) => {
            crate::handle_bot_event(work_event(work));
            Ok(EffectOutcome::default())
        }
        _ => Err(ProtocolError::new(
            ErrorCode::NoPet,
            "the badge companion does not support this action",
        )),
    }
}

/// 把协议的 `work_status` 折成既有的 [`BotEvent::StatusChanged`]（字段集不变）。
///
/// `state` 映射到 `BotRunState`，`summary` 放状态记号让 `bot_event_work_state` 精确落到对应
/// 工作档位；协议里的可读 `task` 走 `title` 字段（它是现有事件里唯一的人类可读标签），
/// `StatusChanged` 将来加 `task` 字段后可以直接换过来。
pub fn work_event(work: &WorkStatusRequest) -> BotEvent {
    let backend = BackendId::parse(&work.backend).unwrap_or_else(default_backend);
    let (state, token) = match work.state.as_deref() {
        None => (BotRunState::Idle, "idle"),
        Some("thinking") => (BotRunState::Working, "thinking"),
        Some("working") => (BotRunState::Working, "working"),
        Some("result") => (BotRunState::Working, "subagent_completed"),
        Some("waiting") => (BotRunState::NeedsInput, "waiting"),
        Some("success") => (BotRunState::Done, "done"),
        Some("error") => (BotRunState::Error, "error"),
        Some(_) => (BotRunState::Idle, "idle"),
    };
    BotEvent::StatusChanged {
        backend,
        bot_id: work.bot_id.clone(),
        state,
        summary: token.to_owned(),
        title: work.task.clone().or_else(|| work.title.clone()),
    }
}

fn default_backend() -> BackendId {
    BackendId::parse("driver").unwrap_or(BackendId::Dsh)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn work(value: serde_json::Value) -> WorkStatusRequest {
        let parsed = crate::driver::protocol::parse_line(&value.to_string()).expect("parse");
        match parsed.request {
            crate::driver::protocol::Request::WorkStatus(work) => work,
            other => panic!("expected work_status, got {}", other.op()),
        }
    }

    #[test]
    fn work_status_maps_every_state_onto_the_existing_event_fields() {
        let cases = [
            (
                json!({ "v": 1, "type": "work_status", "state": "thinking" }),
                BotRunState::Working,
                "thinking",
            ),
            (
                json!({ "v": 1, "type": "work_status", "state": "working" }),
                BotRunState::Working,
                "working",
            ),
            (
                json!({ "v": 1, "type": "work_status", "state": "result" }),
                BotRunState::Working,
                "subagent_completed",
            ),
            (
                json!({ "v": 1, "type": "work_status", "state": "waiting" }),
                BotRunState::NeedsInput,
                "waiting",
            ),
            (
                json!({ "v": 1, "type": "work_status", "state": "success" }),
                BotRunState::Done,
                "done",
            ),
            (
                json!({ "v": 1, "type": "work_status", "state": "error" }),
                BotRunState::Error,
                "error",
            ),
            (
                json!({ "v": 1, "type": "work_status", "state": null }),
                BotRunState::Idle,
                "idle",
            ),
        ];
        for (frame, expected_state, expected_summary) in cases {
            let event = work_event(&work(frame.clone()));
            let BotEvent::StatusChanged {
                state,
                summary,
                title,
                ..
            } = event
            else {
                panic!("expected status change");
            };
            assert_eq!(state, expected_state, "frame {frame}");
            assert_eq!(summary, expected_summary, "frame {frame}");
            assert_eq!(title, None, "frame {frame}");
        }
    }

    #[test]
    fn work_status_carries_task_and_metadata_without_touching_the_event_contract() {
        let request = work(json!({
            "v": 1,
            "type": "work_status",
            "state": "working",
            "task": "翻翻 README",
            "backend": "alma",
            "bot_id": "helper",
            "conversation_id": "thread-1",
        }));
        let BotEvent::StatusChanged {
            backend,
            bot_id,
            summary,
            title,
            ..
        } = work_event(&request)
        else {
            panic!("expected status change");
        };
        assert_eq!(backend, BackendId::Alma);
        assert_eq!(bot_id, "helper");
        assert_eq!(summary, "working");
        assert_eq!(title.as_deref(), Some("翻翻 README"));

        // 默认后端不落在 dsh / alma 上，避免和真实后端的桌宠工作态互相覆盖。
        let default = work(json!({ "v": 1, "type": "work_status", "state": "working" }));
        let BotEvent::StatusChanged {
            backend, bot_id, ..
        } = work_event(&default)
        else {
            panic!("expected status change");
        };
        assert_eq!(backend.as_str(), "driver");
        assert_eq!(bot_id, "driver");
    }
}
