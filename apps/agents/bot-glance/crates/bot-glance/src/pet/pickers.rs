//! 纯选择逻辑：随机抽取、事件档位、权重掷骰与分类选择（dsh-pet `shared/pickers.ts` 移植）。
//!
//! 所有随机入口都显式接受 RNG 闭包，测试注入固定序列；空池一律返回 `Option::None`，
//! 不把 JS 的 `undefined` 静默当成有效值。

use super::config::{Category, EventSlot, Facing, Weights};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// 缺省随机源（仅给不带 rng 的规格接口用；运行时与确定性测试走 `_with_rng`）。
static FALLBACK_RNG_STATE: AtomicU64 = AtomicU64::new(0);

/// 进程内共享的缺省掷骰：xorshift64，首次用时间与进程号播种。
pub fn default_random() -> f64 {
    let mut x = FALLBACK_RNG_STATE.load(Ordering::Relaxed);
    if x == 0 {
        x = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0x9E37_79B9_7F4A_7C15, |duration| duration.as_nanos() as u64)
            ^ u64::from(std::process::id());
        if x == 0 {
            x = 0x9E37_79B9_7F4A_7C15;
        }
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    FALLBACK_RNG_STATE.store(x, Ordering::Relaxed);
    ((x >> 11) as f64) / ((1u64 << 53) as f64)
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

/// 从池里等概率抽一个；`exclude` 存在时先过滤 `!= exclude`，过滤后为空退回原池。
pub fn pick<'a>(
    pool: &'a [String],
    exclude: Option<&str>,
    rng: &mut dyn FnMut() -> f64,
) -> Option<&'a str> {
    if pool.is_empty() {
        return None;
    }
    let filtered: Vec<&'a String> = match exclude {
        Some(excluded) => pool
            .iter()
            .filter(|item| item.as_str() != excluded)
            .collect(),
        None => Vec::new(),
    };
    let source: Vec<&'a String> = if exclude.is_some() && !filtered.is_empty() {
        filtered
    } else {
        pool.iter().collect()
    };
    let index = index_of(rng(), source.len());
    Some(source[index].as_str())
}

/// 事件档位取值：字符串槽位原样返回（忽略 exclude）；数组槽位按 [`pick`] 过滤/回退。
pub fn pick_slot(
    slot: &EventSlot,
    exclude: Option<&str>,
    rng: &mut dyn FnMut() -> f64,
) -> Option<String> {
    match slot {
        EventSlot::One(name) => Some(name.clone()),
        EventSlot::Many(names) => pick(names, exclude, rng).map(str::to_owned),
    }
}

/// 槽位是否包含某动画名（数组槽位穿透查成员）。
pub fn slot_includes(slot: &EventSlot, anim: &str) -> bool {
    match slot {
        EventSlot::One(name) => name == anim,
        EventSlot::Many(names) => names.iter().any(|name| name == anim),
    }
}

/// 事件池是否包含某动画名。
pub fn pool_includes(pool: &[EventSlot], anim: &str) -> bool {
    pool.iter().any(|slot| slot_includes(slot, anim))
}

/// 整个 `events` 段是否包含某动画名。
pub fn is_event_anim(events: &BTreeMap<String, Vec<EventSlot>>, anim: &str) -> bool {
    events.values().any(|pool| pool_includes(pool, anim))
}

/// 工作状态播完后的续播决策：多候选档位返回下一候选（排除当前），否则 `None`。
pub fn next_work_status_anim(
    pool: &[EventSlot],
    current: &str,
    rng: &mut dyn FnMut() -> f64,
) -> Option<String> {
    let index = pool.iter().position(|slot| slot_includes(slot, current))?;
    let slot = &pool[index];
    match slot {
        EventSlot::One(_) => None,
        EventSlot::Many(names) if names.len() <= 1 => None,
        EventSlot::Many(_) => pick_slot(slot, Some(current), rng),
    }
}

/// 挑一套睡觉动作：整池随机选一套，不选段内项；空数组返回 `None`。
pub fn pick_sleep_set<'a, T>(sets: &'a [T], rng: &mut dyn FnMut() -> f64) -> Option<&'a T> {
    if sets.is_empty() {
        return None;
    }
    Some(&sets[index_of(rng(), sets.len())])
}

/// 生成 `[min, max)` 区间内的随机整数（结果仍按整数步长取整）。
pub fn random_between(min: f64, max: f64, rng: &mut dyn FnMut() -> f64) -> i64 {
    (min + rng() * (max - min)).floor() as i64
}

/// 按权重在分类池中选一个分类；朝右时排除 `noMirror` 分类，过滤后为空回退未过滤集合。
pub fn pick_weighted_category<'a>(
    cats: &'a [Category],
    facing: Facing,
    rng: &mut dyn FnMut() -> f64,
) -> Option<&'a Category> {
    let cats: Vec<&'a Category> = cats
        .iter()
        .filter(|category| !category.actions.is_empty())
        .collect();
    if cats.is_empty() {
        return None;
    }
    let filtered: Vec<&'a Category> = cats
        .iter()
        .copied()
        .filter(|category| !(category.no_mirror && facing == Facing::Right))
        .collect();
    let eligible = if filtered.is_empty() { cats } else { filtered };
    let sum: f64 = eligible.iter().map(|category| category.weight).sum();
    let total_w = if sum == 0.0 || sum.is_nan() { 1.0 } else { sum };
    let mut t = rng() * total_w;
    for category in &eligible {
        t -= category.weight;
        if t <= 0.0 {
            return Some(category);
        }
    }
    eligible.last().copied()
}

/// 掷骰结果类别。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RollKind {
    Idle,
    Turn,
    Move,
    Action,
}

/// 按权重掷骰：roll ∈ [0,1) → 下一个动画类别。
///
/// `fixed` 为真时 turn/move 权重按 0 算；不做归一化，idle 的绝对概率不变，
/// 原本 turn/move 的份额自动归入 action。
pub fn roll_kind(roll: f64, w: &Weights, fixed: bool) -> RollKind {
    let turn = if fixed { 0.0 } else { w.turn };
    let move_weight = if fixed { 0.0 } else { w.move_anim };
    let top_end = (w.idle + turn + move_weight) / 100.0;
    if roll < w.idle / 100.0 {
        return RollKind::Idle;
    }
    if roll < (w.idle + turn) / 100.0 {
        return RollKind::Turn;
    }
    if roll < top_end {
        return RollKind::Move;
    }
    RollKind::Action
}

/// 从分类池选一个动作；无可用分类回退 idle 池（id 记为 `FALLBACK`）。
pub fn pick_category_action(
    cats: &[Category],
    idle: &[String],
    facing: Facing,
    current: &str,
    rng: &mut dyn FnMut() -> f64,
) -> Option<(String, String)> {
    if let Some(category) = pick_weighted_category(cats, facing, rng) {
        let name = pick(&category.actions, Some(current), rng)?;
        return Some((category.id.clone(), name.to_owned()));
    }
    let name = pick(idle, Some(current), rng)?;
    Some(("FALLBACK".to_owned(), name.to_owned()))
}

/// 从事件池（槽位数组）里抽一个槽位：字符串槽位参与「排除当前」比较，数组槽位按引用
/// 永不等于字符串（与上游 `pick(pool, current)` 的 `n !== exclude` 一致）。
pub(crate) fn pick_event_slot<'a>(
    pool: &'a [EventSlot],
    exclude: Option<&str>,
    rng: &mut dyn FnMut() -> f64,
) -> Option<&'a EventSlot> {
    if pool.is_empty() {
        return None;
    }
    if let Some(excluded) = exclude {
        let filtered: Vec<&EventSlot> = pool
            .iter()
            .filter(|slot| !matches!(slot, EventSlot::One(name) if name == excluded))
            .collect();
        if !filtered.is_empty() {
            let index = index_of(rng(), filtered.len());
            return Some(filtered[index]);
        }
    }
    let index = index_of(rng(), pool.len());
    Some(&pool[index])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seq_rng(values: &[f64]) -> impl FnMut() -> f64 + '_ {
        let mut index = 0;
        move || {
            let value = values.get(index).copied().unwrap_or(0.0);
            index += 1;
            value
        }
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn pick_handles_exclude_fallback_and_empty_pool() {
        let pool = strings(&["A", "B"]);
        let mut rng = seq_rng(&[0.1]);
        assert_eq!(pick(&pool, None, &mut rng), Some("A"));
        let mut rng = seq_rng(&[0.9]);
        assert_eq!(pick(&pool, None, &mut rng), Some("B"));
        let only_c = strings(&["B", "C"]);
        let mut rng = seq_rng(&[0.999]);
        assert_eq!(pick(&only_c, Some("B"), &mut rng), Some("C"));
        let solo = strings(&["Solo"]);
        let mut rng = seq_rng(&[0.0]);
        assert_eq!(pick(&solo, Some("Solo"), &mut rng), Some("Solo"));
        assert_eq!(pick(&[], None, &mut rng), None);
        let mut rng = seq_rng(&[0.7]);
        assert_eq!(pick(&pool, None, &mut rng), Some("B"));
        let mut rng = seq_rng(&[0.0]);
        assert_eq!(pick(&pool, None, &mut rng), Some("A"));
    }

    #[test]
    fn pick_slot_slot_membership_and_work_status_rotation() {
        let mut rng = seq_rng(&[0.0]);
        assert_eq!(
            pick_slot(
                &EventSlot::One("工作思考".to_owned()),
                Some("工作思考"),
                &mut rng
            ),
            Some("工作思考".to_owned())
        );
        let slot = EventSlot::Many(strings(&["A", "B"]));
        let mut rng = seq_rng(&[0.1]);
        assert_eq!(pick_slot(&slot, None, &mut rng), Some("A".to_owned()));
        let mut rng = seq_rng(&[0.9]);
        assert_eq!(pick_slot(&slot, None, &mut rng), Some("B".to_owned()));
        let mut rng = seq_rng(&[0.999]);
        assert_eq!(
            pick_slot(&EventSlot::Many(strings(&["B", "C"])), Some("B"), &mut rng),
            Some("C".to_owned())
        );
        let mut rng = seq_rng(&[0.0]);
        assert_eq!(
            pick_slot(&EventSlot::Many(strings(&["Solo"])), Some("Solo"), &mut rng),
            Some("Solo".to_owned())
        );
        assert_eq!(
            pick_slot(&EventSlot::Many(Vec::new()), None, &mut rng),
            None
        );

        let one = EventSlot::One("认真工作".to_owned());
        let many = EventSlot::Many(strings(&["工作思考", "开始工作"]));
        assert!(slot_includes(&one, "认真工作"));
        assert!(!slot_includes(&one, "开始工作"));
        assert!(slot_includes(&many, "开始工作"));
        assert!(pool_includes(&[many.clone(), one.clone()], "工作思考"));
        let mut events = BTreeMap::new();
        events.insert(
            "balance".to_owned(),
            vec![EventSlot::One("余额-钱袋满溢".to_owned())],
        );
        events.insert("workStatus".to_owned(), vec![many.clone(), one.clone()]);
        assert!(is_event_anim(&events, "余额-钱袋满溢"));
        assert!(is_event_anim(&events, "开始工作"));
        assert!(!is_event_anim(&events, "不存在"));

        let ws_pool = vec![
            many,
            one,
            EventSlot::One("长时间工作看表".to_owned()),
            EventSlot::One("工作被打扰".to_owned()),
            EventSlot::One("工作结束".to_owned()),
            EventSlot::One("摸鱼被抓".to_owned()),
        ];
        let mut rng = seq_rng(&[0.999]);
        assert_eq!(
            next_work_status_anim(&ws_pool, "工作思考", &mut rng),
            Some("开始工作".to_owned())
        );
        let mut rng = seq_rng(&[0.0]);
        assert_eq!(
            next_work_status_anim(&ws_pool, "开始工作", &mut rng),
            Some("工作思考".to_owned())
        );
        let mut rng = seq_rng(&[0.5]);
        assert_eq!(next_work_status_anim(&ws_pool, "认真工作", &mut rng), None);
        assert_eq!(
            next_work_status_anim(&[EventSlot::Many(strings(&["Solo"]))], "Solo", &mut rng),
            None
        );
        assert_eq!(next_work_status_anim(&ws_pool, "不存在", &mut rng), None);
        assert_eq!(next_work_status_anim(&[], "认真工作", &mut rng), None);
    }

    #[test]
    fn pick_sleep_set_and_random_between() {
        let sets = [("a", 1), ("b", 2)];
        let mut rng = seq_rng(&[0.0]);
        assert_eq!(pick_sleep_set(&sets, &mut rng), Some(&("a", 1)));
        let mut rng = seq_rng(&[0.999]);
        assert_eq!(pick_sleep_set(&sets, &mut rng), Some(&("b", 2)));
        let empty: [u8; 0] = [];
        let mut rng = seq_rng(&[0.5]);
        assert_eq!(pick_sleep_set(&empty, &mut rng), None);
        let mut rng = seq_rng(&[0.0]);
        assert_eq!(random_between(60.0, 240.0, &mut rng), 60);
        let mut rng = seq_rng(&[0.999999]);
        assert_eq!(random_between(60.0, 240.0, &mut rng), 239);
        let mut rng = seq_rng(&[0.5]);
        assert_eq!(random_between(-120.0, -80.0, &mut rng), -100);
        let mut rng = seq_rng(&[0.0]);
        assert_eq!(random_between(0.5, 2.5, &mut rng), 0);
    }

    #[test]
    fn roll_kind_default_fixed_and_scan() {
        let w = Weights {
            idle: 10.0,
            turn: 5.0,
            move_anim: 5.0,
        };
        assert_eq!(roll_kind(0.0, &w, false), RollKind::Idle);
        assert_eq!(roll_kind(0.0999, &w, false), RollKind::Idle);
        assert_eq!(roll_kind(0.1, &w, false), RollKind::Turn);
        assert_eq!(roll_kind(0.1499, &w, false), RollKind::Turn);
        assert_eq!(roll_kind(0.15, &w, false), RollKind::Move);
        assert_eq!(roll_kind(0.1999, &w, false), RollKind::Move);
        assert_eq!(roll_kind(0.2, &w, false), RollKind::Action);
        assert_eq!(roll_kind(0.9999, &w, false), RollKind::Action);

        assert_eq!(roll_kind(0.0, &w, true), RollKind::Idle);
        assert_eq!(roll_kind(0.0999, &w, true), RollKind::Idle);
        for roll in [0.1, 0.15, 0.1999, 0.9999] {
            assert_eq!(roll_kind(roll, &w, true), RollKind::Action, "roll={roll}");
        }
        for i in 0..1000 {
            let roll = i as f64 / 1000.0;
            let kind = roll_kind(roll, &w, true);
            assert!(matches!(kind, RollKind::Idle | RollKind::Action));
        }
        let zero = Weights {
            idle: 0.0,
            turn: 5.0,
            move_anim: 5.0,
        };
        assert_eq!(roll_kind(0.0, &zero, true), RollKind::Action);
        assert_eq!(roll_kind(0.9999, &zero, true), RollKind::Action);
        // 缺省 options（等价于 fixed=false）与显式 false 行为一致：
        // 逐点断言落点，避免自比较恒真的空壳测试。
        for (roll, expected) in [
            (0.0, RollKind::Idle),
            (0.05, RollKind::Idle),
            (0.12, RollKind::Turn),
            (0.17, RollKind::Move),
            (0.5, RollKind::Action),
            (0.9999, RollKind::Action),
        ] {
            assert_eq!(roll_kind(roll, &w, false), expected, "roll={roll}");
        }
    }

    #[test]
    fn pick_weighted_category_edge_cases_and_fallback() {
        let cats = vec![
            Category {
                id: "普通".to_owned(),
                weight: 0.0,
                no_mirror: false,
                actions: strings(&["a"]),
            },
            Category {
                id: "文字".to_owned(),
                weight: 0.0,
                no_mirror: true,
                actions: strings(&["b"]),
            },
            Category {
                id: "空".to_owned(),
                weight: 100.0,
                no_mirror: false,
                actions: Vec::new(),
            },
        ];
        // 过滤空 actions 后只剩两项，权重和 0：rand=0 → 首个；rand>0 → 最后一项。
        let mut rng = seq_rng(&[0.0]);
        assert_eq!(
            pick_weighted_category(&cats, Facing::Left, &mut rng)
                .map(|category| category.id.as_str()),
            Some("普通")
        );
        let mut rng = seq_rng(&[0.3]);
        assert_eq!(
            pick_weighted_category(&cats, Facing::Left, &mut rng)
                .map(|category| category.id.as_str()),
            Some("文字")
        );
        // 朝右排除 noMirror：只剩普通。
        let mut rng = seq_rng(&[0.3]);
        assert_eq!(
            pick_weighted_category(&cats, Facing::Right, &mut rng)
                .map(|category| category.id.as_str()),
            Some("普通")
        );
        // 全部被排除回退全集（仍可朝右选到文字类）。
        let only_no_mirror = vec![Category {
            id: "文字".to_owned(),
            weight: 5.0,
            no_mirror: true,
            actions: strings(&["b"]),
        }];
        let mut rng = seq_rng(&[0.5]);
        assert_eq!(
            pick_weighted_category(&only_no_mirror, Facing::Right, &mut rng)
                .map(|category| category.id.as_str()),
            Some("文字")
        );
        let mut rng = seq_rng(&[0.5]);
        assert!(pick_weighted_category(&[], Facing::Left, &mut rng).is_none());
        assert!(pick_weighted_category(&cats[2..], Facing::Left, &mut rng).is_none());

        let mut rng = seq_rng(&[0.0, 0.0]);
        let action = pick_category_action(
            &[],
            &strings(&["idle1", "idle2"]),
            Facing::Left,
            "idle1",
            &mut rng,
        );
        assert_eq!(action, Some(("FALLBACK".to_owned(), "idle2".to_owned())));
        let mut rng = seq_rng(&[0.0]);
        assert_eq!(
            pick_category_action(&[], &[], Facing::Left, "x", &mut rng),
            None
        );
    }
}
