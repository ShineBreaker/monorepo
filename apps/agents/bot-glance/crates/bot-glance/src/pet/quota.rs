//! 额度来源、选项与提醒判定：Magpie 与本机 AI UsageBar 两种来源。
//!
//! - 抓取：[`fetch`] 交给调用方丢到后台线程。Magpie 走 loopback HTTP
//!   `GET {magpie_url}/v1/magpie/quotas`；AI UsageBar 走固定子进程
//!   `ai-usagebar usage --json`。两者都限时、失败静默返回 `None`，不把响应体或错误正文写进日志。
//! - 选项：[`options`] 给出设置界面可选的稳定 ID 与可读标签（套餐、窗口两级）。
//! - 展示：[`select`] 按显示目标挑一条读数，空字符串表示取全局最低剩余。
//! - 提醒：[`Tracker`] 保存每个窗口的基线、阈值越线与耗尽/回满状态；一次采样只回报最严重的一项。
//!
//! 稳定键（`plan_id` / `window_id`）只由套餐与账户的散列构成，不含明文账号；可读标签同样不含账号。
//! 本模块只做纯逻辑与后台抓取，不碰 GTK、不读写配置。

use super::balance;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 来源取值：Magpie（本机 HTTP）。
pub const SOURCE_MAGPIE: &str = "magpie";
/// 来源取值：AI UsageBar（本机 CLI）。
pub const SOURCE_USAGEBAR: &str = "usagebar";
/// 提醒场景：低额阈值向下穿越。
pub const SCENE_LOW: &str = "balance.low";
/// 提醒场景：某个窗口耗尽。
pub const SCENE_EMPTY: &str = "balance.empty";
/// 提醒场景：全部关注窗口均耗尽。
pub const SCENE_ALL_EMPTY: &str = "balance.all_empty";
/// 提醒场景：某个窗口回满。
pub const SCENE_FULL: &str = "balance.full";
/// 关注列表里跟随显示目标的取值。
pub const WATCH_DISPLAY: &str = "@display";

/// Magpie 额度查询路径（拼在基址后）。
const MAGPIE_PATH: &str = "v1/magpie/quotas";
/// AI UsageBar 的命令名与固定参数，与上游 v1.64.0 的 `usage --json` 一致。
const USAGEBAR_BIN: &str = "ai-usagebar";
const USAGEBAR_ARGS: [&str; 2] = ["usage", "--json"];
/// 子进程总超时：查询失败按缺失处理，绝不阻塞调用线程。
const COMMAND_TIMEOUT: Duration = Duration::from_secs(6);
/// 子进程轮询间隔。
const POLL_INTERVAL: Duration = Duration::from_millis(20);
/// 响应体上限，避免异常输出吃内存。
const MAX_BODY_BYTES: u64 = 4 * 1024 * 1024;
/// 可读标签的最大字符数。
const LABEL_MAX_CHARS: usize = 64;
/// 稳定标识可读段的长度上限。
const SLUG_MAX_CHARS: usize = 32;
/// 标签分段分隔符（与既有 `provider · window` 风格一致）。
const LABEL_SEP: &str = " · ";
/// 上游把 Claude 活动会话放在同名分组下：那是单会话上下文占用，不是额度窗口。
const SESSIONS_GROUP: &str = "Sessions";
/// 窗口名缺失或无法折叠时的兜底窗口标识。
const DEFAULT_WINDOW_ID: &str = "window";
/// 满额基准：剩余百分比达到 100 视为回满。
const FULL_LEVEL: f64 = 100.0;

/// 一条有效额度窗口的读数。
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// 套餐稳定标识（不含明文账号）。
    pub plan_id: String,
    /// 窗口稳定标识（套餐内唯一）。
    pub window_id: String,
    /// 可读套餐名（不含账号）。
    pub plan: String,
    /// 可读窗口名。
    pub window: String,
    /// 剩余百分比，0..=100。
    pub remaining: f64,
    /// 来源取值：`magpie` / `usagebar`。
    pub source: String,
    /// 上游给出的重置时间原文（缺失为空串），目前只作展示与调试用。
    pub resets_at: String,
    /// 上游标记为陈旧缓存读数；陈旧读数不参与提醒判定。
    pub stale: bool,
}

impl Reading {
    /// 窗口的唯一稳定键 `{plan_id}/{window_id}`。
    pub fn key(&self) -> String {
        format!("{}/{}", self.plan_id, self.window_id)
    }
}

/// 提醒规则，与 `config::QuotaSettings` 除来源外的字段一一对应。
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// 显示目标：空 = 全局最低，或套餐 ID / 窗口键。
    pub display: String,
    /// 提醒范围：空 = 全部；可含 [`WATCH_DISPLAY`] 与套餐 ID / 窗口键。
    pub watch: Vec<String>,
    /// 低额阈值（剩余百分比，1..=99）；空 = 关闭低额提醒。
    pub thresholds: Vec<u8>,
    /// 任一关注窗口耗尽时提醒。
    pub any_empty: bool,
    /// 全部关注窗口耗尽时提醒。
    pub all_empty: bool,
    /// 关注窗口回满时提醒。
    pub full: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            display: String::new(),
            watch: Vec::new(),
            thresholds: vec![20, 5],
            any_empty: true,
            all_empty: true,
            full: false,
        }
    }
}

/// 一次判定命中的提醒。
#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub reading: Reading,
    pub scene: &'static str,
    /// 仅 `balance.low` 携带被穿越的阈值。
    pub threshold: Option<u8>,
}

/// 抓取并解析指定来源。失败返回 `None`；拿到完整响应但没有任何有效窗口时返回 `Some(vec![])`。
///
/// Magpie 走 [`balance::fetch_body_blocking`]（限时 5 秒、禁重定向与代理、只接受 loopback 基址）；
/// AI UsageBar 走固定命令并带总超时。两条路径都不读取任何凭据文件。
pub fn fetch(source: &str, magpie_url: &str) -> Option<Vec<Reading>> {
    match source.trim() {
        SOURCE_MAGPIE => {
            let body = balance::fetch_body_blocking(magpie_url, MAGPIE_PATH)?;
            parse_magpie(&body)
        }
        SOURCE_USAGEBAR => {
            let body = run_command(USAGEBAR_BIN, &USAGEBAR_ARGS, COMMAND_TIMEOUT)?;
            parse_usagebar(&body)
        }
        other => {
            log::debug!("pet: quota source not supported: {other}");
            None
        }
    }
}

/// 解析 Magpie `/v1/magpie/quotas` 响应体：非法 JSON 或缺少 `data` 数组返回 `None`。
///
/// 同一 provider 下可能有多个账户（`user` 不同），账户标识只参与散列，不出现在 ID 与标签里。
pub fn parse_magpie(body: &[u8]) -> Option<Vec<Reading>> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let data = value.get("data")?.as_array()?;
    let mut rows = Vec::new();
    for item in data {
        let provider = clean_text(text_of(item.get("provider")));
        let name = clean_text(text_of(item.get("name")));
        let plan = clean_text(text_of(item.get("plan")));
        let account = text_of(item.get("user")).trim();

        let base = first_non_empty([&name, &provider]);
        let base = if base.is_empty() {
            "Magpie".to_owned()
        } else {
            base
        };
        let plan_label = if plan.is_empty() || plan.eq_ignore_ascii_case(&base) {
            base.clone()
        } else {
            format!("{base}{LABEL_SEP}{plan}")
        };
        let plan_id = magpie_plan_id(&provider, &name, &plan, account);

        let Some(windows) = item.get("windows").and_then(Value::as_array) else {
            continue;
        };
        for window in windows {
            let Some(remaining) = valid_percent(window.get("remaining")) else {
                continue;
            };
            let window_label = clean_text(text_of(window.get("name")));
            rows.push(Reading {
                plan_id: plan_id.clone(),
                window_id: window_slug(&window_label),
                plan: plan_label.clone(),
                window: window_label,
                remaining,
                source: SOURCE_MAGPIE.to_owned(),
                resets_at: clean_text(text_of(window.get("resetsAt"))),
                stale: false,
            });
        }
    }
    Some(finish(rows))
}

/// 解析 AI UsageBar `usage --json`（`schema_version: 1`）响应体：非法 JSON 或缺少 `entries` 返回 `None`。
///
/// 只收百分比额度窗口：
/// - 固定窗口的 `percent` 是已用百分比，剩余 = `100 - percent`；带 `reading: "left"` 的补给型窗口
///   里 `percent` 本身即剩余（上游 `tui/panels.rs` 的 `regen_last_metric` 语义）。
/// - `headline: "value"`（预付费余额行）、`model_pool: true`（单模型额度池）与 `group: "Sessions"`
///   （单会话上下文占用）都不是共享额度窗口，跳过。
/// - `status: "error"` 或非空 `error` 的条目整条跳过；`stale: true` 的条目保留标记但不参与提醒。
/// - 缺失、非法或非数字的百分比跳过，绝不当作 0。
pub fn parse_usagebar(body: &[u8]) -> Option<Vec<Reading>> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let entries = value.get("entries")?.as_array()?;
    let mut rows = Vec::new();
    for entry in entries {
        if entry_failed(entry) {
            continue;
        }
        let stale = entry.get("stale").and_then(Value::as_bool).unwrap_or(false);
        let entry_id = text_of(entry.get("id")).trim();
        let (vendor_slug, account) = split_account(entry_id);

        let mut base = vendor_label(text_of(entry.get("display_name")));
        if base.is_empty() {
            base = vendor_label(text_of(entry.get("name")));
        }
        if base.is_empty() {
            base = clean_text(text_of(entry.get("short_name")));
        }
        if base.is_empty() {
            base = clean_text(&vendor_slug);
        }
        if base.is_empty() {
            base = "UsageBar".to_owned();
        }
        let plan_id = usagebar_plan_id(&vendor_slug, account.as_deref());

        for (heading, metric) in metric_rows(entry) {
            if !is_quota_metric(metric) {
                continue;
            }
            let Some(remaining) = metric_remaining(metric) else {
                continue;
            };
            let label = clean_text(text_of(metric.get("label")));
            let (window_label, window_source) = match (heading.is_empty(), label.is_empty()) {
                (true, _) => (label.clone(), label.clone()),
                (false, true) => (heading.clone(), heading.clone()),
                (false, false) => (
                    format!("{heading}{LABEL_SEP}{label}"),
                    format!("{heading}-{label}"),
                ),
            };
            rows.push(Reading {
                plan_id: plan_id.clone(),
                window_id: window_slug(&window_source),
                plan: base.clone(),
                window: window_label,
                remaining,
                source: SOURCE_USAGEBAR.to_owned(),
                resets_at: clean_text(text_of(metric.get("reset_at"))),
                stale,
            });
        }
    }
    Some(finish(rows))
}

/// 设置界面可选项：先是套餐，紧跟它自己的窗口；标签不含账号。
pub fn options(rows: &[Reading]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut plans: HashSet<&str> = HashSet::new();
    for row in rows {
        if plans.insert(row.plan_id.as_str()) {
            out.push((row.plan_id.clone(), row.plan.clone()));
        }
        let label = if row.window.is_empty() {
            row.plan.clone()
        } else {
            format!("{}{LABEL_SEP}{}", row.plan, row.window)
        };
        out.push((row.key(), label));
    }
    out
}

/// 按显示目标挑一条读数：空 = 全局最低；窗口键精确命中；套餐 ID 取该套餐内最低。
/// 指定的套餐或窗口不在当前读数里时返回 `None`，绝不悄悄换成别的套餐。
pub fn select<'a>(rows: &'a [Reading], display: &str) -> Option<&'a Reading> {
    let refs: Vec<&Reading> = rows.iter().collect();
    pick(&refs, display)
}

/// 提醒追踪器：按窗口保存基线、已触发的阈值与上次读数，按套餐保存受限状态。
#[derive(Default)]
pub struct Tracker {
    windows: HashMap<String, WindowState>,
    /// 套餐 ID → 是否受限（该套餐关注窗口里有一个归零）。
    plan_limited: HashMap<String, bool>,
    /// 关注范围为“全部”时见过的套餐集合：用来发现某个套餐整条缺失。
    known_plans: BTreeSet<String>,
    all_empty: Option<bool>,
}

#[derive(Clone, Debug)]
struct WindowState {
    remaining: f64,
    /// 当前处于生效状态的阈值层级，升序。
    tripped: BTreeSet<u8>,
}

impl Tracker {
    /// 观察一次采样，返回本次最严重的一条提醒。
    ///
    /// 规则：
    /// - 某个窗口的第一次有效读数、某个套餐的第一次有效观测都只建基线，不提醒。
    /// - 低额只在“向下穿越含等于”时提醒：剩余 `<=` 某个尚未触发的阈值（窗口级）。
    /// - 耗尽按**套餐**记：关注窗口里只要有一个归零，该套餐即受限；套餐从不受限变为受限时给
    ///   `balance.empty`。套餐内其它窗口仍然 > 0 也算受限。
    /// - 所有关注套餐都受限时给 `balance.all_empty`；只要有一个关注套餐本次完全没有观测到
    ///   （窗口缺失、条目失败、陈旧读数），就不更新也不触发全空，缺失绝不当 0。
    /// - 低额阈值与耗尽开关互相独立：关掉耗尽提醒后跌到 0 仍按最低阈值提醒，阈值列表为空时
    ///   跌到 0 仍按耗尽提醒。
    /// - 回满是窗口级上行边沿：上次读数不到 100、本次到达 100。
    /// - 恢复到阈值以上（或离开 0）会清掉对应状态，再跌回去能重新触发。
    /// - 一次采样命中多项时只回报最严重的一项（全部耗尽 > 耗尽 > 低额 > 回满），其余状态照样更新。
    pub fn observe(&mut self, rows: &[Reading], rules: &Rules) -> Option<Alert> {
        let current = effective_rows(rows);
        let watched = watched_keys(&current, rules);
        let thresholds = normalized_thresholds(&rules.thresholds);

        let mut candidates: Vec<Candidate> = Vec::new();
        for (order, (key, reading)) in current.iter().enumerate() {
            let levels = tripped_levels(reading.remaining, &thresholds);
            let is_watched = watched.contains(key.as_str());
            if !self.windows.contains_key(key.as_str()) {
                // 第一次有效读数：只建基线。
                self.windows.insert(
                    key.clone(),
                    WindowState {
                        remaining: reading.remaining,
                        tripped: levels,
                    },
                );
                continue;
            }
            let Some(state) = self.windows.get_mut(key.as_str()) else {
                continue;
            };
            if is_watched {
                if let Some(level) = levels.difference(&state.tripped).next().copied() {
                    candidates.push(Candidate::new(
                        Rank::Low,
                        order,
                        reading,
                        SCENE_LOW,
                        Some(level),
                    ));
                }
                if reading.remaining >= FULL_LEVEL && state.remaining < FULL_LEVEL {
                    candidates.push(Candidate::new(Rank::Full, order, reading, SCENE_FULL, None));
                }
            }
            state.remaining = reading.remaining;
            state.tripped = levels;
        }

        // 套餐 → 本次观测到的最严重关注窗口（None = 本次没有任何关注窗口出现）。
        let plans = self.observed_plans(&current, &watched, rules);
        for (plan, observed) in &plans {
            let Some((order, reading)) = observed else {
                continue;
            };
            let limited = reading.remaining <= 0.0;
            let previous = self.plan_limited.insert(plan.clone(), limited);
            if limited && previous == Some(false) {
                candidates.push(Candidate::new(
                    Rank::Empty,
                    *order,
                    reading,
                    SCENE_EMPTY,
                    None,
                ));
            }
        }
        // 只有每个关注套餐本次都观测到了，才更新全空状态；缺失期间保持原状。
        if !plans.is_empty() && plans.values().all(Option::is_some) {
            let all_limited = plans
                .values()
                .flatten()
                .all(|(_, reading)| reading.remaining <= 0.0);
            let previous = self.all_empty.replace(all_limited);
            if previous == Some(false) && all_limited {
                if let Some((order, reading)) =
                    plans
                        .values()
                        .flatten()
                        .min_by(|(left_order, left), (right_order, right)| {
                            left.remaining
                                .total_cmp(&right.remaining)
                                .then_with(|| left_order.cmp(right_order))
                        })
                {
                    candidates.push(Candidate::new(
                        Rank::AllEmpty,
                        *order,
                        reading,
                        SCENE_ALL_EMPTY,
                        None,
                    ));
                }
            }
        }

        candidates
            .into_iter()
            .filter(|candidate| scene_enabled(candidate.rank, rules))
            .min_by(|left, right| {
                left.rank
                    .cmp(&right.rank)
                    .then_with(|| left.remaining.total_cmp(&right.remaining))
                    .then_with(|| left.order.cmp(&right.order))
            })
            .map(|candidate| Alert {
                reading: candidate.reading.clone(),
                scene: candidate.scene,
                threshold: candidate.threshold,
            })
    }

    /// 目标套餐 → 本次观测到的最严重关注窗口。关注范围为“全部”时用历史见过的套餐集合
    /// （这样整条消失的套餐会留下“未观测”这一事实），否则用关注列表解析出的套餐集合。
    fn observed_plans<'a>(
        &mut self,
        current: &[(String, &'a Reading)],
        watched: &HashSet<String>,
        rules: &Rules,
    ) -> BTreeMap<String, Option<(usize, &'a Reading)>> {
        let universe: BTreeSet<String> = if rules.watch.is_empty() {
            self.known_plans
                .extend(current.iter().map(|(_, reading)| reading.plan_id.clone()));
            self.known_plans.clone()
        } else {
            declared_plans(current, rules)
        };
        universe
            .into_iter()
            .map(|plan| {
                let worst = current
                    .iter()
                    .enumerate()
                    .filter(|(_, (key, reading))| {
                        reading.plan_id == plan && watched.contains(key.as_str())
                    })
                    .map(|(order, (_, reading))| (order, *reading))
                    .min_by(|(left_order, left), (right_order, right)| {
                        left.remaining
                            .total_cmp(&right.remaining)
                            .then_with(|| left_order.cmp(right_order))
                    });
                (plan, worst)
            })
            .collect()
    }
}

/// 严重程度，数值越小越严重。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
enum Rank {
    AllEmpty,
    Empty,
    Low,
    Full,
}

struct Candidate<'a> {
    rank: Rank,
    remaining: f64,
    order: usize,
    reading: &'a Reading,
    scene: &'static str,
    threshold: Option<u8>,
}

impl<'a> Candidate<'a> {
    fn new(
        rank: Rank,
        order: usize,
        reading: &'a Reading,
        scene: &'static str,
        threshold: Option<u8>,
    ) -> Self {
        Self {
            rank,
            remaining: reading.remaining,
            order,
            reading,
            scene,
            threshold,
        }
    }
}

fn scene_enabled(rank: Rank, rules: &Rules) -> bool {
    match rank {
        Rank::AllEmpty => rules.all_empty,
        Rank::Empty => rules.any_empty,
        Rank::Low => true,
        Rank::Full => rules.full,
    }
}

/// 参与判定的读数：非陈旧、数值合法，按稳定键去重（先出现者胜），保持原顺序。
fn effective_rows(rows: &[Reading]) -> Vec<(String, &Reading)> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for row in rows {
        if row.stale || !row.remaining.is_finite() || !(0.0..=100.0).contains(&row.remaining) {
            continue;
        }
        let key = row.key();
        if seen.insert(key.clone()) {
            out.push((key, row));
        }
    }
    out
}

/// 关注范围解析：空 = 全部；`@display` = 当前显示目标；套餐 ID = 该套餐全部窗口；窗口键精确命中。
fn watched_keys(current: &[(String, &Reading)], rules: &Rules) -> HashSet<String> {
    if rules.watch.is_empty() {
        return current.iter().map(|(key, _)| key.clone()).collect();
    }
    let refs: Vec<&Reading> = current.iter().map(|(_, reading)| *reading).collect();
    let mut out = HashSet::new();
    for item in &rules.watch {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        if item == WATCH_DISPLAY {
            if let Some(reading) = pick(&refs, &rules.display) {
                out.insert(reading.key());
            }
            continue;
        }
        if current.iter().any(|(key, _)| key.as_str() == item) {
            out.insert(item.to_owned());
            continue;
        }
        for (key, reading) in current {
            if reading.plan_id == item {
                out.insert(key.clone());
            }
        }
    }
    out
}

/// 当前生效的阈值层级：剩余 `<=` 阈值即命中。
fn tripped_levels(remaining: f64, thresholds: &[u8]) -> BTreeSet<u8> {
    let mut levels = BTreeSet::new();
    for threshold in thresholds {
        if remaining <= f64::from(*threshold) {
            levels.insert(*threshold);
        }
    }
    levels
}

/// 归一化阈值：只保留 1..=99、去重、升序。
fn normalized_thresholds(thresholds: &[u8]) -> Vec<u8> {
    let mut levels: Vec<u8> = thresholds
        .iter()
        .copied()
        .filter(|value| (1..=99).contains(value))
        .collect();
    levels.sort_unstable();
    levels.dedup();
    levels
}

fn pick<'a>(rows: &[&'a Reading], display: &str) -> Option<&'a Reading> {
    let wanted = display.trim();
    if wanted.is_empty() {
        return lowest(rows.iter().copied());
    }
    if let Some(row) = rows.iter().find(|row| row.key() == wanted) {
        return Some(row);
    }
    lowest(rows.iter().copied().filter(|row| row.plan_id == wanted))
}

/// 关注列表里声明的套餐集合：套餐 ID 直接给出，窗口键取其套餐段，`@display` 取当前显示目标
/// 所属套餐；显示目标离线时它什么也不算，于是不会误报全空。
fn declared_plans(current: &[(String, &Reading)], rules: &Rules) -> BTreeSet<String> {
    let refs: Vec<&Reading> = current.iter().map(|(_, reading)| *reading).collect();
    let mut plans = BTreeSet::new();
    for item in &rules.watch {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        if item == WATCH_DISPLAY {
            if let Some(reading) = pick(&refs, &rules.display) {
                plans.insert(reading.plan_id.clone());
            }
            continue;
        }
        match item.split_once('/') {
            Some((plan, _)) => {
                plans.insert(plan.to_owned());
            }
            None => {
                plans.insert(item.to_owned());
            }
        }
    }
    plans
}

fn lowest<'a>(rows: impl Iterator<Item = &'a Reading>) -> Option<&'a Reading> {
    let mut best: Option<&Reading> = None;
    for row in rows {
        if !row.remaining.is_finite() {
            continue;
        }
        if best.is_none_or(|current| row.remaining < current.remaining) {
            best = Some(row);
        }
    }
    best
}

/// 收尾：按稳定键去重、给重名套餐加不泄露身份的稳定短标签。
fn finish(rows: Vec<Reading>) -> Vec<Reading> {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut rows: Vec<Reading> = rows
        .into_iter()
        .filter(|row| seen.insert(row.key()))
        .collect();
    disambiguate(&mut rows);
    rows
}

/// 同名套餐（或同名 provider 的多账户）用 `#` 加稳定散列短标签区分；标签来自 ID 散列，不含账号。
fn disambiguate(rows: &mut [Reading]) {
    let mut owners: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for row in rows.iter() {
        owners
            .entry(row.plan.clone())
            .or_default()
            .insert(row.plan_id.clone());
    }
    for row in rows.iter_mut() {
        if owners.get(&row.plan).is_some_and(|ids| ids.len() > 1) {
            row.plan = format!("{}{LABEL_SEP}#{}", row.plan, short_tag(&row.plan_id));
        }
    }
}

fn magpie_plan_id(provider: &str, name: &str, plan: &str, account: &str) -> String {
    let mut parts = vec![SOURCE_MAGPIE.to_owned()];
    for field in [provider, name, plan] {
        let part = slug(field);
        if !part.is_empty() && !parts.iter().any(|existing| existing == &part) {
            parts.push(part);
        }
    }
    if !account.is_empty() {
        parts.push(account_tag(account));
    }
    parts.join(":")
}

fn usagebar_plan_id(vendor_slug: &str, account: Option<&str>) -> String {
    let mut parts = vec![SOURCE_USAGEBAR.to_owned()];
    let vendor = slug(vendor_slug);
    if !vendor.is_empty() {
        parts.push(vendor);
    }
    if let Some(account) = account.map(str::trim).filter(|value| !value.is_empty()) {
        parts.push(account_tag(account));
    }
    parts.join(":")
}

fn split_account(id: &str) -> (String, Option<String>) {
    match id.split_once('@') {
        Some((vendor, account)) => (vendor.to_owned(), Some(account.to_owned())),
        None => (id.to_owned(), None),
    }
}

/// 账户标识的稳定散列标签：只保留散列，不保留明文。
fn account_tag(identity: &str) -> String {
    format!("u{}", short_tag(identity))
}

fn short_tag(text: &str) -> String {
    format!("{:06x}", fnv1a64(text) & 0x00ff_ffff)
}

fn fnv1a64(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// 稳定标识的可读段：小写 ASCII 字母数字，其余折叠成 `-`；含非 ASCII 时补散列后缀以免撞车。
fn slug(text: &str) -> String {
    let text = text.trim();
    if text.is_empty() {
        return String::new();
    }
    let mut ascii = String::new();
    for ch in text.chars() {
        if ascii.len() >= SLUG_MAX_CHARS {
            break;
        }
        if ch.is_ascii_alphanumeric() {
            ascii.push(ch.to_ascii_lowercase());
        } else if !ascii.is_empty() && !ascii.ends_with('-') {
            ascii.push('-');
        }
    }
    let ascii = ascii.trim_end_matches('-');
    let non_ascii = !text.is_ascii();
    match (ascii.is_empty(), non_ascii) {
        (true, _) => format!("h{}", short_tag(text)),
        (false, true) => format!("{ascii}-{}", short_tag(text)),
        (false, false) => ascii.to_owned(),
    }
}

/// 窗口标识：包一层兜底，窗口名缺失时也给一个稳定 ID。
fn window_slug(source: &str) -> String {
    let slug = slug(source);
    if slug.is_empty() {
        DEFAULT_WINDOW_ID.to_owned()
    } else {
        slug
    }
}

/// 上游标签清洗：去掉控制符与双向控制符，折叠空白、截断长度。
fn clean_text(raw: &str) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    let mut pending_space = false;
    for ch in raw.chars() {
        if ch.is_control()
            || matches!(
                ch,
                '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
            )
        {
            continue;
        }
        if ch.is_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if count >= LABEL_MAX_CHARS {
            break;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
            count += 1;
            if count >= LABEL_MAX_CHARS {
                break;
            }
        }
        out.push(ch);
        count += 1;
    }
    out
}

fn text_of(value: Option<&Value>) -> &str {
    value.and_then(Value::as_str).unwrap_or("")
}

fn first_non_empty<'a>(candidates: impl IntoIterator<Item = &'a String>) -> String {
    candidates
        .into_iter()
        .find(|value| !value.is_empty())
        .cloned()
        .unwrap_or_default()
}

fn valid_percent(value: Option<&Value>) -> Option<f64> {
    value
        .and_then(Value::as_f64)
        .filter(|remaining| remaining.is_finite() && (0.0..=100.0).contains(remaining))
}

/// `display_name` / `name` 里的账号段在 ` · ` 之后，只取前半段作为可读套餐名。
fn vendor_label(raw: &str) -> String {
    let head = raw.split(LABEL_SEP).next().unwrap_or("").trim();
    clean_text(head)
}

fn entry_failed(entry: &Value) -> bool {
    if entry.get("status").and_then(Value::as_str) == Some("error") {
        return true;
    }
    entry.get("error").is_some_and(|error| match error {
        Value::Null => false,
        Value::String(text) => !text.trim().is_empty(),
        _ => true,
    })
}

/// 取出条目里的百分比行，并带上所在标题（上游 `sections` 里空值的 Text 行是标题）。
/// `sections` 是完整有序视图，`metrics` 是它的百分比派生视图；两者都在时只读 `sections`。
fn metric_rows(entry: &Value) -> Vec<(String, &Value)> {
    let mut out = Vec::new();
    if let Some(sections) = entry.get("sections").and_then(Value::as_array) {
        let mut heading = String::new();
        for section in sections {
            match section.get("type").and_then(Value::as_str) {
                Some("metric") => out.push((heading.clone(), section)),
                Some("text") => {
                    let empty_value = section
                        .get("value")
                        .and_then(Value::as_str)
                        .is_none_or(|value| value.is_empty());
                    if empty_value {
                        heading = clean_text(text_of(section.get("label")));
                    } else {
                        heading.clear();
                    }
                }
                Some("spacer") => {}
                _ => heading.clear(),
            }
        }
        return out;
    }
    if let Some(metrics) = entry.get("metrics").and_then(Value::as_array) {
        for metric in metrics {
            out.push((clean_text(text_of(metric.get("group"))), metric));
        }
    }
    out
}

/// 是不是一条百分比额度窗口行。
fn is_quota_metric(metric: &Value) -> bool {
    match metric.get("headline").and_then(Value::as_str) {
        None | Some("percent") => {}
        Some(_) => return false,
    }
    if metric.get("model_pool").and_then(Value::as_bool) == Some(true) {
        return false;
    }
    if metric.get("group").and_then(Value::as_str) == Some(SESSIONS_GROUP) {
        return false;
    }
    true
}

/// 百分比行的剩余量：`reading: "left"` 时 `percent` 即剩余，否则剩余 = `100 - percent`。
/// 超过 100% 的用量按耗尽（0 剩余）计；缺失、非数字或负值返回 `None`（跳过，不当 0）。
fn metric_remaining(metric: &Value) -> Option<f64> {
    let to_left = metric.get("reading").and_then(Value::as_str) == Some("left");
    let percent = metric
        .get("percent_precise")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite() && *value >= 0.0)
        .or_else(|| {
            metric
                .get("percent")
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && *value >= 0.0)
        })?;
    let clamped = percent.clamp(0.0, 100.0);
    Some(if to_left { clamped } else { 100.0 - clamped })
}

/// 跑固定命令取标准输出：限时、禁交互、失败返回 `None`。
/// 超时或非零退出都先杀子进程再返回，不阻塞调用线程。
fn run_command(program: &str, args: &[&str], timeout: Duration) -> Option<Vec<u8>> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| log::debug!("pet: quota command unavailable"))
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = stdout
            .by_ref()
            .take(MAX_BODY_BYTES)
            .read_to_end(&mut buffer);
        buffer
    });
    let deadline = Instant::now() + timeout;
    let mut succeeded = false;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                succeeded = status.success();
                break;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    log::debug!("pet: quota command timed out");
                    break;
                }
                std::thread::sleep(POLL_INTERVAL);
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    if !succeeded {
        // 子进程已回收，读线程会自行结束；这里不 join，避免异常管道把调用线程卡住。
        return None;
    }
    reader.join().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// Magpie 脱敏夹具：同 provider 同名套餐的多账户、非法与非数字窗口。
    const MAGPIE_FIXTURE: &str = r#"{
      "data": [
        {
          "provider": "anthropic",
          "name": "Claude",
          "plan": "Pro",
          "user": "alice@example.com",
          "windows": [
            {"name": "Session (5h)", "remaining": 42.5, "resetsAt": "2026-12-28T19:00:00Z"},
            {"name": "Weekly (7d)", "remaining": 78, "resetsAt": "2027-01-03T09:00:00Z"}
          ]
        },
        {
          "provider": "anthropic",
          "name": "Claude",
          "plan": "Pro",
          "user": "bob@example.com",
          "windows": [
            {"name": "Session (5h)", "remaining": 12, "resetsAt": "2026-12-28T19:00:00Z"}
          ]
        },
        {
          "provider": "openai",
          "name": "Codex",
          "plan": "Plus",
          "user": "",
          "windows": [
            {"name": "Weekly", "remaining": 100},
            {"name": "null", "remaining": null},
            {"name": "over", "remaining": 120},
            {"name": "neg", "remaining": -1},
            {"name": "text", "remaining": "50"},
            {"name": "bool", "remaining": true}
          ]
        },
        {"provider": "broken", "name": "Broken"}
      ]
    }"#;

    /// AI UsageBar 脱敏夹具：按上游 `usage --json`（schema_version 1）结构裁剪。
    const USAGEBAR_FIXTURE: &str = r#"{
      "schema_version": 1,
      "primary": "anthropic@work",
      "entries": [
        {
          "id": "anthropic@work",
          "name": "anthropic · work",
          "display_name": "Claude · work",
          "short_name": "CLA",
          "icon": "*",
          "plan": null,
          "status": "ready",
          "error": null,
          "stale": false,
          "fetched_at": "2026-12-28T14:00:00Z",
          "metrics": [
            {"label": "Session (5h)", "percent": 42, "value": "42%", "detail": "Resets in 4h", "headline": "percent", "severity": "low", "reset_at": "2026-12-28T19:00:00Z", "window_secs": 18000},
            {"label": "Weekly (7d)", "percent": 71, "percent_precise": 71.4, "value": "71.4%", "detail": "Resets in 6d", "headline": "percent", "severity": "mid", "reset_at": "2027-01-03T09:00:00Z", "window_secs": 604800}
          ],
          "sections": [
            {"type": "spacer"},
            {"type": "metric", "label": "Session (5h)", "percent": 42, "value": "42%", "detail": "Resets in 4h", "headline": "percent", "severity": "low", "reset_at": "2026-12-28T19:00:00Z"},
            {"type": "metric", "label": "Weekly (7d)", "percent": 71, "percent_precise": 71.4, "value": "71.4%", "detail": "Resets in 6d", "headline": "percent", "severity": "mid", "reset_at": "2027-01-03T09:00:00Z"}
          ]
        },
        {
          "id": "anthropic@home",
          "name": "anthropic · home",
          "display_name": "Claude · home",
          "short_name": "CLA",
          "status": "ready",
          "error": null,
          "stale": false,
          "metrics": [],
          "sections": [
            {"type": "metric", "label": "Session (5h)", "percent": 0, "value": "0%", "detail": "", "headline": "percent", "severity": "critical", "reset_at": "2026-12-28T19:00:00Z"}
          ]
        },
        {
          "id": "synthetic@home",
          "name": "synthetic · home",
          "display_name": "Synthetic · home",
          "short_name": "SYN",
          "status": "ready",
          "error": null,
          "stale": false,
          "metrics": [],
          "sections": [
            {"type": "spacer"},
            {"type": "metric", "label": "Weekly credits", "percent": 85, "percent_precise": 85.0, "value": "85%", "detail": "Regenerates 2% in 3d", "headline": "percent", "severity": "high", "regen": "2%", "reading": "left"}
          ]
        },
        {
          "id": "cursor",
          "name": "cursor",
          "display_name": "Cursor",
          "short_name": "CUR",
          "status": "ready",
          "error": null,
          "stale": false,
          "metrics": [],
          "sections": [
            {"type": "spacer"},
            {"type": "metric", "label": "Cursor Models", "percent": 80, "value": "80%", "detail": "", "headline": "percent", "severity": "high", "reset_at": "2026-09-30T12:00:00Z"},
            {"type": "text", "label": "On-Demand", "value": "$1.25 / $5.00", "percent": 25, "severity": "low"},
            {"type": "metric", "label": "On-Demand", "percent": 25, "value": "$1.25 / $5.00", "detail": "", "headline": "value", "severity": "low"}
          ]
        },
        {
          "id": "deepseek",
          "name": "deepseek",
          "display_name": "DeepSeek",
          "short_name": "DEE",
          "status": "error",
          "error": "HTTP 401 unauthorized",
          "stale": false,
          "metrics": [],
          "sections": [
            {"type": "metric", "label": "Credits", "percent": 0, "value": "0%", "detail": "", "headline": "percent", "severity": "critical"}
          ]
        },
        {
          "id": "antigravity@acct",
          "name": "antigravity · acct",
          "display_name": "Antigravity · a***@example.com",
          "short_name": "ANT",
          "status": "ready",
          "error": null,
          "stale": true,
          "metrics": [],
          "sections": [
            {"type": "spacer"},
            {"type": "metric", "label": "Gemini", "percent": 95, "value": "95%", "detail": "", "headline": "percent", "severity": "critical", "group": "Sessions"},
            {"type": "metric", "label": "Gemini 4 Argon", "percent": 96, "value": "96%", "detail": "", "headline": "percent", "severity": "critical", "model_pool": true},
            {"type": "metric", "label": "Session (5h)", "percent": 10, "value": "10%", "detail": "", "headline": "percent", "severity": "low", "reset_at": "2026-12-28T19:00:00Z"}
          ]
        }
      ]
    }"#;

    fn magpie_rows() -> Vec<Reading> {
        parse_magpie(MAGPIE_FIXTURE.as_bytes()).expect("magpie fixture parses")
    }

    fn usagebar_rows() -> Vec<Reading> {
        parse_usagebar(USAGEBAR_FIXTURE.as_bytes()).expect("usagebar fixture parses")
    }

    /// 单窗口的最小工具，用来快速构造回放样本。
    fn reading(plan_id: &str, window_id: &str, remaining: f64) -> Reading {
        Reading {
            plan_id: plan_id.to_owned(),
            window_id: window_id.to_owned(),
            plan: plan_id.to_owned(),
            window: window_id.to_owned(),
            remaining,
            source: SOURCE_MAGPIE.to_owned(),
            resets_at: String::new(),
            stale: false,
        }
    }

    #[test]
    fn magpie_fixture_keeps_valid_windows_and_hashes_accounts() {
        let rows = magpie_rows();
        // 3 个账户共 4 个有效窗口：alice 两条、bob 一条、openai 一条（非法值全部跳过）。
        assert_eq!(rows.len(), 4, "{rows:#?}");
        assert_eq!(rows[0].remaining, 42.5);
        assert_eq!(rows[0].window, "Session (5h)");
        assert_eq!(rows[0].window_id, "session-5h");
        assert_eq!(rows[1].window_id, "weekly-7d");
        assert_eq!(rows[1].remaining, 78.0);
        assert_eq!(rows[2].remaining, 12.0);
        assert_eq!(rows[3].plan_id, "magpie:openai:codex:plus");
        assert_eq!(rows[3].window_id, "weekly");
        assert_eq!(rows[3].remaining, 100.0);
        assert!(rows.iter().all(|row| row.source == SOURCE_MAGPIE));
        assert!(rows.iter().all(|row| !row.stale));

        // 同 provider 同套餐的两个账户 ID 不同，且都不含明文账号。
        assert_ne!(rows[0].plan_id, rows[2].plan_id);
        assert!(rows[0].plan_id.starts_with("magpie:anthropic:claude:pro:u"));
        for row in &rows {
            assert!(!row.plan_id.contains('@'), "{}", row.plan_id);
            assert!(!row.plan_id.contains("alice"), "{}", row.plan_id);
            assert!(!row.plan_id.contains("bob"), "{}", row.plan_id);
            assert!(!row.plan.contains('@'), "{}", row.plan);
            assert!(!row.window.contains('@'), "{}", row.window);
        }
        // 重名套餐用稳定散列短标签区分，两个账户标签不同。
        assert!(
            rows[0].plan.starts_with("Claude · Pro · #"),
            "{}",
            rows[0].plan
        );
        assert_eq!(rows[0].plan, rows[1].plan);
        assert!(
            rows[2].plan.starts_with("Claude · Pro · #"),
            "{}",
            rows[2].plan
        );
        assert_ne!(rows[0].plan, rows[2].plan);
    }

    #[test]
    fn magpie_parse_tolerates_missing_and_rejects_broken_documents() {
        assert!(parse_magpie(b"{oops").is_none());
        assert!(parse_magpie(br#"{"quota": []}"#).is_none());
        assert!(parse_magpie(b"[]").is_none());
        // 完整文档但没有任何有效窗口：返回空表，由调用方理解为“本次没有读数”。
        assert_eq!(parse_magpie(br#"{"data": []}"#), Some(Vec::new()));
        assert_eq!(
            parse_magpie(br#"{"data": [{"windows": [{"name": "w", "remaining": null}]}]}"#),
            Some(Vec::new())
        );
        // 缺 provider/name/plan 时退回来源名，窗口名缺失也不 panic。
        let rows = parse_magpie(br#"{"data": [{"windows": [{"remaining": 30}]}]}"#).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].plan, "Magpie");
        assert_eq!(rows[0].plan_id, "magpie");
        assert_eq!(rows[0].window_id, "window");
        assert_eq!(rows[0].window, "");
        // 中文套餐名不靠 ASCII 折叠撞车：两个套餐 ID 必须不同。
        let rows = parse_magpie(
            r#"{"data": [
              {"provider": "p", "name": "套餐甲", "windows": [{"name": "周额度", "remaining": 10}]},
              {"provider": "p", "name": "套餐乙", "windows": [{"name": "周额度", "remaining": 20}]}
            ]}"#
            .as_bytes(),
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_ne!(rows[0].plan_id, rows[1].plan_id);
        assert!(
            rows[0].plan_id.len() > "magpie:p".len(),
            "{}",
            rows[0].plan_id
        );
        // 中文窗口名折叠不出 ASCII，用散列兜底而不是空 ID。
        assert!(!rows[0].window_id.is_empty());
    }

    #[test]
    fn usagebar_fixture_uses_used_percent_and_skips_non_quota_rows() {
        let rows = usagebar_rows();
        // anthropic@work 2 条、anthropic@home 1 条、synthetic 1 条、cursor 1 条、antigravity 1 条；
        // deepseek 整条失败跳过，On-Demand 余额行、model_pool 与 Sessions 分组都跳过。
        assert_eq!(rows.len(), 6, "{rows:#?}");

        let work = &rows[0];
        assert!(
            work.plan_id.starts_with("usagebar:anthropic:u"),
            "{}",
            work.plan_id
        );
        assert_eq!(work.plan_id.len(), "usagebar:anthropic:u".len() + 6);
        assert_eq!(work.remaining, 58.0, "percent 42 是已用百分比");
        assert_eq!(work.window, "Session (5h)");
        assert_eq!(work.window_id, "session-5h");
        assert_eq!(work.resets_at, "2026-12-28T19:00:00Z");
        // percent_precise 优先，保留小数。
        assert!(
            (rows[1].remaining - 28.6).abs() < 1e-9,
            "{}",
            rows[1].remaining
        );
        assert_eq!(rows[1].window_id, "weekly-7d");
        assert!(rows.iter().all(|row| row.source == SOURCE_USAGEBAR));

        // 同 provider 的第二个账户：ID 不同，两个标签都被稳定区分，都不含账号明文。
        assert_ne!(rows[0].plan_id, rows[2].plan_id);
        assert!(rows[0].plan.starts_with("Claude · #"), "{}", rows[0].plan);
        assert!(rows[2].plan.starts_with("Claude · #"), "{}", rows[2].plan);
        assert_ne!(rows[0].plan, rows[2].plan);
        assert_eq!(rows[2].remaining, 100.0, "已用 0% 即剩余 100%");

        // reading: "left" 的补给型窗口：percent 本身就是剩余。
        let synthetic = rows
            .iter()
            .find(|row| row.plan_id.starts_with("usagebar:synthetic"))
            .unwrap();
        assert_eq!(synthetic.remaining, 85.0);
        assert_eq!(synthetic.window_id, "weekly-credits");

        // Cursor 只剩 percent 行，value 行与非百分比文本行都不进来。
        let cursor = rows
            .iter()
            .find(|row| row.plan_id == "usagebar:cursor")
            .unwrap();
        assert_eq!(cursor.remaining, 20.0);
        assert_eq!(cursor.window_id, "cursor-models");
        assert_eq!(
            rows.iter()
                .filter(|row| row.plan.starts_with("Cursor"))
                .count(),
            1
        );

        // Antigravity：只留 Session，且整条标记为陈旧读数。
        let anti = rows
            .iter()
            .find(|row| row.plan_id.starts_with("usagebar:antigravity"))
            .unwrap();
        assert!(anti.stale);
        assert_eq!(anti.remaining, 90.0);
        assert_eq!(anti.plan, "Antigravity");
        assert!(!anti.plan.contains("example.com"), "{}", anti.plan);
        assert!(!anti.plan_id.contains("acct"), "{}", anti.plan_id);
        assert_eq!(
            rows.iter()
                .filter(|row| row.plan.contains("Antigravity"))
                .count(),
            1
        );

        // 失败条目（deepseek）一条都不产生。
        assert!(rows.iter().all(|row| !row.plan.starts_with("DeepSeek")));
        // 全量检查：任何标签/ID 都不含账号明文。
        for row in &rows {
            for leaked in ["@work", "@home", "a***@example.com", "acct", "gmail"] {
                assert!(!row.plan.contains(leaked), "{} 含 {}", row.plan, leaked);
                assert!(!row.window.contains(leaked), "{} 含 {}", row.window, leaked);
                assert!(
                    !row.plan_id.contains(leaked),
                    "{} 含 {}",
                    row.plan_id,
                    leaked
                );
                assert!(
                    !row.window_id.contains(leaked),
                    "{} 含 {}",
                    row.window_id,
                    leaked
                );
            }
        }
    }

    #[test]
    fn usagebar_parse_handles_metrics_view_and_broken_documents() {
        assert!(parse_usagebar(b"{oops").is_none());
        assert!(parse_usagebar(br#"{"schema_version": 1}"#).is_none());
        assert_eq!(
            parse_usagebar(br#"{"schema_version": 1, "entries": []}"#),
            Some(Vec::new())
        );

        // 只有 metrics 视图（没有 sections）时也能读，并用 group 作为标题。
        let rows = parse_usagebar(
            br#"{"schema_version": 1, "entries": [
              {"id": "openai", "name": "openai", "display_name": "Codex", "status": "ready", "error": null,
               "metrics": [
                 {"label": "5h", "percent": 90, "headline": "percent"},
                 {"label": "7d", "percent": 40, "headline": "percent"},
                 {"label": "Breakdown", "percent": 50, "group": "SuperGrok"}
               ]}
            ]}"#,
        )
        .unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].remaining, 10.0);
        assert_eq!(rows[1].remaining, 60.0);
        assert_eq!(rows[2].window, "SuperGrok · Breakdown");
        assert_eq!(rows[2].window_id, "supergrok-breakdown");
        assert_eq!(rows[0].plan_id, "usagebar:openai");
        assert_eq!(rows[0].plan, "Codex");

        // 旧形状（cursor_paced_report.json 一类的 sections-only 文档）照样能读。
        let rows = parse_usagebar(
            br#"{"schema_version": 1, "entries": [
              {"id": "cursor", "display_name": "Cursor", "plan": "Cursor Ultra", "sections": [
                {"type": "metric", "label": "Cursor Models", "percent": 70, "value": "70%",
                 "headline": "percent", "severity": "mid", "detail": "", "reset_at": "2026-09-30T12:00:00Z"}
              ]}
            ]}"#,
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].remaining, 30.0);
        assert_eq!(rows[0].plan, "Cursor");

        // 非法百分比一律跳过，绝不当作 0。
        let rows = parse_usagebar(
            br#"{"schema_version": 1, "entries": [
              {"id": "x", "display_name": "X", "status": "ready", "error": null, "metrics": [
                {"label": "missing", "headline": "percent"},
                {"label": "null", "percent": null, "headline": "percent"},
                {"label": "text", "percent": "40", "headline": "percent"},
                {"label": "neg", "percent": -1, "headline": "percent"},
                {"label": "over", "percent": 130, "headline": "percent"},
                {"label": "unknown-headline", "percent": 10, "headline": "money"}
              ]}
            ]}"#,
        )
        .unwrap();
        // 只有 over 有效：用量 130% 按耗尽（剩余 0）计。
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].window, "over");
        assert_eq!(rows[0].remaining, 0.0);

        // error 非空但 status 缺失也算失败。
        let rows = parse_usagebar(
            br#"{"schema_version": 1, "entries": [
              {"id": "y", "display_name": "Y", "error": "boom", "metrics": [{"label": "w", "percent": 10}]},
              {"id": "z", "display_name": "Z", "error": null, "metrics": [{"label": "w", "percent": 10}]}
            ]}"#,
        )
        .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].plan, "Z");
    }

    #[test]
    fn options_and_select_cover_plans_windows_and_strict_targets() {
        let rows = magpie_rows();
        let listed = options(&rows);
        // 3 个套餐 + 4 个窗口。
        assert_eq!(listed.len(), 7, "{listed:#?}");
        assert_eq!(listed[0].0, rows[0].plan_id);
        assert_eq!(listed[0].1, rows[0].plan);
        assert_eq!(listed[1].0, rows[0].key());
        assert_eq!(
            listed[1].1,
            format!("{}{LABEL_SEP}{}", rows[0].plan, rows[0].window)
        );
        assert_eq!(listed[2].0, rows[1].key());
        assert_eq!(listed[3].0, rows[2].plan_id);
        for (id, label) in &listed {
            assert!(!label.contains('@'), "{label}");
            assert!(id.starts_with("magpie:"), "{id}");
        }

        // 空目标 = 全局最低。
        assert_eq!(select(&rows, "").map(|row| row.remaining), Some(12.0));
        assert_eq!(select(&rows, "   ").map(|row| row.remaining), Some(12.0));
        // 窗口键精确命中。
        assert_eq!(
            select(&rows, &rows[1].key()).map(|row| row.remaining),
            Some(78.0)
        );
        // 套餐 ID 取该套餐内最低窗口。
        assert_eq!(
            select(&rows, &rows[0].plan_id).map(|row| row.window_id.clone()),
            Some("session-5h".to_owned())
        );
        assert_eq!(
            select(&rows, &rows[0].plan_id).map(|row| row.remaining),
            Some(42.5)
        );
        // 指定的套餐/窗口不在读数里：返回 None，不悄悄换成别的套餐。
        assert!(select(&rows, "magpie:gone:away").is_none());
        assert!(select(&rows, &format!("{}/gone", rows[0].plan_id)).is_none());
        // 只留下别的套餐时，被指定的套餐仍然离线。
        let only_other: Vec<Reading> = rows
            .iter()
            .filter(|row| row.plan_id == rows[3].plan_id)
            .cloned()
            .collect();
        assert!(select(&only_other, &rows[0].plan_id).is_none());
        assert!(select(&only_other, &rows[0].key()).is_none());
        // 并列最低取先出现者。
        let tie = vec![reading("p", "a", 5.0), reading("p", "b", 5.0)];
        assert_eq!(
            select(&tie, "").map(|row| row.window_id.clone()),
            Some("a".to_owned())
        );
        // 空表没有可选项也没有读数。
        assert!(options(&[]).is_empty());
        assert!(select(&[], "").is_none());
    }

    #[test]
    fn tracker_first_reading_is_a_silent_baseline() {
        let rules = Rules::default();
        // 首读就已经低于阈值且已耗尽，也只建基线。
        for remaining in [90.0, 20.0, 10.0, 0.0] {
            let mut tracker = Tracker::default();
            let rows = vec![reading("p", "w", remaining)];
            assert_eq!(
                tracker.observe(&rows, &rules),
                None,
                "首读 {remaining}% 不提醒"
            );
            // 首读之后继续同值也不提醒。
            assert_eq!(tracker.observe(&rows, &rules), None);
        }
    }

    #[test]
    fn tracker_threshold_downward_crossing_is_inclusive_and_rearms() {
        let mut tracker = Tracker::default();
        let rules = Rules::default();
        let step = |tracker: &mut Tracker, remaining: f64| {
            tracker.observe(&[reading("p", "w", remaining)], &rules)
        };
        assert_eq!(step(&mut tracker, 30.0), None, "基线");
        // 等于阈值即算穿越。
        let alert = step(&mut tracker, 20.0).expect("20% 触发");
        assert_eq!(alert.scene, SCENE_LOW);
        assert_eq!(alert.threshold, Some(20));
        assert_eq!(alert.reading.remaining, 20.0);
        // 一直低不重复。
        assert_eq!(step(&mut tracker, 19.0), None);
        assert_eq!(step(&mut tracker, 20.0), None);
        // 更深一层阈值再触发。
        let alert = step(&mut tracker, 5.0).expect("5% 触发");
        assert_eq!(alert.threshold, Some(5));
        assert_eq!(step(&mut tracker, 4.0), None);
        // 回到阈值以上再武装，再跌下来重新触发。
        assert_eq!(step(&mut tracker, 25.0), None);
        let alert = step(&mut tracker, 19.9).expect("重新触发");
        assert_eq!(alert.threshold, Some(20));
        assert_eq!(step(&mut tracker, 3.0).expect("更深层").threshold, Some(5));
    }

    #[test]
    fn tracker_jump_over_two_thresholds_reports_only_the_deepest() {
        let mut tracker = Tracker::default();
        let rules = Rules::default();
        assert_eq!(tracker.observe(&[reading("p", "w", 90.0)], &rules), None);
        let alert = tracker
            .observe(&[reading("p", "w", 3.0)], &rules)
            .expect("一次跨两档只报一次");
        assert_eq!(alert.scene, SCENE_LOW);
        assert_eq!(alert.threshold, Some(5), "只报最严重的一档");
        // 两档都已处于触发状态，继续低位不重复。
        assert_eq!(tracker.observe(&[reading("p", "w", 4.0)], &rules), None);
    }

    #[test]
    fn tracker_empty_all_empty_and_recovery_edges() {
        let mut tracker = Tracker::default();
        let rows = |a: f64, b: f64| vec![reading("p1", "w", a), reading("p2", "w", b)];
        let rules = Rules::default();
        assert_eq!(tracker.observe(&rows(50.0, 60.0), &rules), None, "基线");

        // 一个窗口耗尽：补 balance.empty。
        let alert = tracker.observe(&rows(0.0, 60.0), &rules).expect("耗尽提醒");
        assert_eq!(alert.scene, SCENE_EMPTY);
        assert_eq!(alert.threshold, None);
        assert_eq!(alert.reading.plan_id, "p1");
        assert_eq!(
            tracker.observe(&rows(0.0, 60.0), &rules),
            None,
            "一直空不重复"
        );

        // 全部耗尽：补 balance.all_empty。
        let alert = tracker.observe(&rows(0.0, 0.0), &rules).expect("全空提醒");
        assert_eq!(alert.scene, SCENE_ALL_EMPTY);
        assert_eq!(alert.threshold, None);
        assert_eq!(tracker.observe(&rows(0.0, 0.0), &rules), None);

        // 恢复一个窗口：不提醒（阈值仍生效但未穿越）。
        assert_eq!(tracker.observe(&rows(100.0, 0.0), &rules), None);
        // 再次全空：重新触发。
        let alert = tracker
            .observe(&rows(0.0, 0.0), &rules)
            .expect("恢复后能重触发");
        assert_eq!(alert.scene, SCENE_ALL_EMPTY);
    }

    #[test]
    fn tracker_full_alert_is_upward_edge_and_switchable() {
        let rules = Rules {
            full: true,
            ..Rules::default()
        };
        let mut tracker = Tracker::default();
        let step = |tracker: &mut Tracker, remaining: f64, rules: &Rules| {
            tracker.observe(&[reading("p", "w", remaining)], rules)
        };
        assert_eq!(step(&mut tracker, 40.0, &rules), None, "基线");
        let alert = step(&mut tracker, 100.0, &rules).expect("回满提醒");
        assert_eq!(alert.scene, SCENE_FULL);
        assert_eq!(alert.threshold, None);
        assert_eq!(step(&mut tracker, 100.0, &rules), None, "一直满不重复");
        assert_eq!(step(&mut tracker, 99.0, &rules), None);
        assert_eq!(
            step(&mut tracker, 100.0, &rules).map(|a| a.scene),
            Some(SCENE_FULL)
        );

        // 默认关闭时回满不提醒。
        let mut off = Tracker::default();
        let rules_off = Rules::default();
        assert_eq!(off.observe(&[reading("p", "w", 10.0)], &rules_off), None);
        assert_eq!(off.observe(&[reading("p", "w", 100.0)], &rules_off), None);
    }

    #[test]
    fn tracker_missing_rows_and_stale_readings_never_alert_or_reset_state() {
        let mut tracker = Tracker::default();
        let rules = Rules::default();
        assert_eq!(tracker.observe(&[reading("p", "w", 30.0)], &rules), None);
        let alert = tracker
            .observe(&[reading("p", "w", 10.0)], &rules)
            .expect("越线");
        assert_eq!(alert.threshold, Some(20));

        // 缺失：不提醒，也不清状态。
        assert_eq!(tracker.observe(&[], &rules), None);
        assert_eq!(tracker.observe(&[reading("other", "w", 1.0)], &rules), None);
        // 恢复出现但仍在低位：不重复提醒。
        assert_eq!(tracker.observe(&[reading("p", "w", 10.0)], &rules), None);
        // 缺失期间恢复，再次出现低位就能重新触发。
        assert_eq!(tracker.observe(&[reading("p", "w", 50.0)], &rules), None);
        assert_eq!(tracker.observe(&[], &rules), None);
        let alert = tracker
            .observe(&[reading("p", "w", 8.0)], &rules)
            .expect("重新触发");
        assert_eq!(alert.threshold, Some(20));

        // 陈旧读数：不建基线、不触发、不改状态。
        let mut stale_tracker = Tracker::default();
        let mut stale = reading("p", "w", 3.0);
        stale.stale = true;
        assert_eq!(stale_tracker.observe(&[stale.clone()], &rules), None);
        assert_eq!(
            stale_tracker.observe(&[reading("p", "w", 50.0)], &rules),
            None
        );
        assert_eq!(
            stale_tracker.observe(&[stale], &rules),
            None,
            "陈旧读数不参与判定"
        );

        // 非法数值同样跳过。
        let mut bad = reading("p", "w", 10.0);
        bad.remaining = f64::NAN;
        assert_eq!(tracker.observe(&[bad], &rules), None);
    }

    #[test]
    fn tracker_windows_are_independent_and_one_sample_reports_the_worst() {
        let mut tracker = Tracker::default();
        let rules = Rules::default();
        let rows = |a: f64, b: f64| vec![reading("p1", "w", a), reading("p2", "w", b)];
        assert_eq!(tracker.observe(&rows(50.0, 50.0), &rules), None, "各自基线");

        // p1 单独越线：只有 p1 进状态。
        let alert = tracker.observe(&rows(15.0, 50.0), &rules).expect("p1 越线");
        assert_eq!(alert.reading.plan_id, "p1");
        // 同一次采样里 p2 越线、p1 归零：只报最严重的耗尽。
        let alert = tracker.observe(&rows(0.0, 15.0), &rules).expect("取最严重");
        assert_eq!(alert.scene, SCENE_EMPTY);
        assert_eq!(alert.reading.plan_id, "p1");
        // p2 的越线已经记进状态，下一次采样不再补报。
        assert_eq!(tracker.observe(&rows(0.0, 14.0), &rules), None);

        // 两个窗口各自独立恢复再触发。
        assert_eq!(tracker.observe(&rows(100.0, 14.0), &rules), None);
        let alert = tracker
            .observe(&rows(0.0, 14.0), &rules)
            .expect("p1 重新耗尽");
        assert_eq!(alert.reading.plan_id, "p1");
        assert_eq!(alert.scene, SCENE_EMPTY);
    }

    #[test]
    fn tracker_exhaustion_is_judged_per_plan_not_per_window() {
        // 每个套餐两个窗口：只要一个归零，套餐就算受限，另一个窗口 > 0 也一样。
        let rows = |a_session: f64, b_session: f64| {
            vec![
                reading("p1", "session", a_session),
                reading("p1", "weekly", 80.0),
                reading("p2", "session", b_session),
                reading("p2", "weekly", 70.0),
            ]
        };
        let rules = Rules::default();
        let mut tracker = Tracker::default();
        assert_eq!(tracker.observe(&rows(50.0, 50.0), &rules), None, "基线");

        // p1 的 session 归零、weekly 仍 80：套餐受限 → balance.empty。
        let alert = tracker.observe(&rows(0.0, 50.0), &rules).expect("套餐受限");
        assert_eq!(alert.scene, SCENE_EMPTY);
        assert_eq!(alert.reading.plan_id, "p1");
        assert_eq!(alert.reading.window_id, "session");
        // 同一套餐另一个窗口也归零：套餐已经受限，不重复提醒。
        let alert = tracker
            .observe(&rows(0.0, 0.0), &rules)
            .expect("第二个套餐受限");
        assert_eq!(alert.scene, SCENE_ALL_EMPTY, "两个套餐都受限");
        assert_eq!(tracker.observe(&rows(0.0, 0.0), &rules), None);

        // p1 的 session 恢复，但 p2 仍受限 → 不再是全空。
        assert_eq!(tracker.observe(&rows(40.0, 0.0), &rules), None);
        // p1 再次归零 → 又全空。
        let alert = tracker
            .observe(&rows(0.0, 0.0), &rules)
            .expect("恢复后重新全空");
        assert_eq!(alert.scene, SCENE_ALL_EMPTY);
    }

    #[test]
    fn tracker_missing_plan_window_never_reads_as_all_empty() {
        let rows = |p1: Option<f64>, p2: Option<f64>| {
            let mut out = Vec::new();
            if let Some(remaining) = p1 {
                out.push(reading("p1", "session", remaining));
                out.push(reading("p1", "weekly", 80.0));
            }
            if let Some(remaining) = p2 {
                out.push(reading("p2", "session", remaining));
                out.push(reading("p2", "weekly", 70.0));
            }
            out
        };
        let rules = Rules::default();
        let mut tracker = Tracker::default();
        assert_eq!(tracker.observe(&rows(Some(50.0), Some(50.0)), &rules), None);

        // p1 受限，p2 整条缺失：缺失不能当 0，所以不报全空。
        let alert = tracker
            .observe(&rows(Some(0.0), None), &rules)
            .expect("p1 受限");
        assert_eq!(alert.scene, SCENE_EMPTY, "缺失的套餐不算受限");
        assert_eq!(alert.reading.plan_id, "p1");
        // 接着 p2 带着 0 出现：两个套餐都受限 → 全空。
        let alert = tracker
            .observe(&rows(Some(0.0), Some(0.0)), &rules)
            .expect("全空");
        assert_eq!(alert.scene, SCENE_ALL_EMPTY);
        // 全空之后 p2 又缺失：既不再报，也不清掉全空状态。
        assert_eq!(tracker.observe(&rows(Some(0.0), None), &rules), None);
        assert_eq!(tracker.observe(&rows(Some(0.0), Some(0.0)), &rules), None);

        // 只监控单窗口时按指定窗口算：p1 的 session 归零算受限，weekly 归零不算。
        let only_session = Rules {
            watch: vec!["p1/session".to_owned(), "p2/session".to_owned()],
            ..Rules::default()
        };
        let mut tracker = Tracker::default();
        assert_eq!(
            tracker.observe(&rows(Some(50.0), Some(50.0)), &only_session),
            None
        );
        let weekly_zero_only = vec![
            reading("p1", "session", 50.0),
            reading("p1", "weekly", 0.0),
            reading("p2", "session", 50.0),
            reading("p2", "weekly", 0.0),
        ];
        assert_eq!(
            tracker.observe(&weekly_zero_only, &only_session),
            None,
            "没被监控的窗口归零不算受限"
        );
        // 被监控窗口缺失也不算受限。
        let session_missing = vec![reading("p1", "weekly", 0.0), reading("p2", "weekly", 0.0)];
        assert_eq!(tracker.observe(&session_missing, &only_session), None);
        // 被监控窗口真的归零才报。
        let session_zero = vec![
            reading("p1", "session", 0.0),
            reading("p1", "weekly", 50.0),
            reading("p2", "session", 50.0),
            reading("p2", "weekly", 50.0),
        ];
        let alert = tracker
            .observe(&session_zero, &only_session)
            .expect("指定窗口归零");
        assert_eq!(alert.scene, SCENE_EMPTY);
        assert_eq!(alert.reading.plan_id, "p1");
    }

    #[test]
    fn tracker_display_target_offline_never_falls_back_or_reports_all_empty() {
        let rows = |p1: f64| vec![reading("p1", "session", p1), reading("p2", "session", 0.0)];
        let rules = Rules {
            display: "p1".to_owned(),
            watch: vec![WATCH_DISPLAY.to_owned()],
            ..Rules::default()
        };
        let mut tracker = Tracker::default();
        assert_eq!(tracker.observe(&rows(50.0), &rules), None);
        // p1 离线（只剩 p2）：显示目标无读数，也不许换成 p2；更不许报全空。
        let only_p2 = vec![reading("p2", "session", 0.0)];
        assert_eq!(tracker.observe(&only_p2, &rules), None);
        assert_eq!(tracker.observe(&only_p2, &rules), None);
        // p1 回来并且归零：重新按边沿判定。只关注一个套餐时“全部”就是它自己。
        let alert = tracker.observe(&rows(0.0), &rules).expect("显示目标归零");
        assert_eq!(alert.scene, SCENE_ALL_EMPTY);
        assert_eq!(alert.reading.plan_id, "p1");
    }

    #[test]
    fn tracker_watch_scope_limits_alerts_without_losing_state() {
        let rows = vec![reading("p1", "w", 50.0), reading("p2", "w", 50.0)];
        // 只关注 p2：p1 跌到 0 不提醒。
        let rules = Rules {
            watch: vec!["p2".to_owned()],
            ..Rules::default()
        };
        let mut tracker = Tracker::default();
        assert_eq!(tracker.observe(&rows, &rules), None);
        let drop_p1 = vec![reading("p1", "w", 0.0), reading("p2", "w", 50.0)];
        assert_eq!(tracker.observe(&drop_p1, &rules), None, "未关注窗口不提醒");
        // 把 p1 加进关注：状态一直在跟，不会忽然补报。
        let widened = Rules {
            watch: vec!["p1".to_owned(), "p2".to_owned()],
            ..Rules::default()
        };
        assert_eq!(tracker.observe(&drop_p1, &widened), None);
        // 关注列表里的窗口键精确命中。
        let by_key = Rules {
            watch: vec!["p1/w".to_owned()],
            ..Rules::default()
        };
        let mut tracker = Tracker::default();
        assert_eq!(tracker.observe(&rows, &by_key), None);
        // 只关注一个套餐的窗口时，套餐受限就等于“全部受限”。
        assert_eq!(
            tracker.observe(&drop_p1, &by_key).map(|a| a.scene),
            Some(SCENE_ALL_EMPTY)
        );

        // @display 跟随显示目标：显示 p2 时只看 p2。
        let follow = Rules {
            display: "p2".to_owned(),
            watch: vec![WATCH_DISPLAY.to_owned()],
            ..Rules::default()
        };
        let mut tracker = Tracker::default();
        assert_eq!(tracker.observe(&rows, &follow), None);
        assert_eq!(
            tracker.observe(&drop_p1, &follow),
            None,
            "显示目标没跌就不提醒"
        );
        let drop_p2 = vec![reading("p1", "w", 50.0), reading("p2", "w", 15.0)];
        let alert = tracker.observe(&drop_p2, &follow).expect("显示目标跌了");
        assert_eq!(alert.reading.plan_id, "p2");
        assert_eq!(alert.threshold, Some(20));
    }

    #[test]
    fn tracker_threshold_switches_shape_which_scenes_fire() {
        // 低额关闭：只剩耗尽提醒。
        let no_thresholds = Rules {
            thresholds: Vec::new(),
            ..Rules::default()
        };
        let mut tracker = Tracker::default();
        let both = |p1: f64, p2: f64| vec![reading("p1", "w", p1), reading("p2", "w", p2)];
        assert_eq!(tracker.observe(&both(50.0, 50.0), &no_thresholds), None);
        assert_eq!(tracker.observe(&both(15.0, 50.0), &no_thresholds), None);
        let alert = tracker
            .observe(&both(0.0, 50.0), &no_thresholds)
            .expect("耗尽");
        assert_eq!(alert.scene, SCENE_EMPTY);
        assert_eq!(alert.reading.plan_id, "p1");

        // 关闭耗尽提醒时，跌到 0 仍按最低阈值提醒。
        let no_empty = Rules {
            any_empty: false,
            all_empty: false,
            ..Rules::default()
        };
        let mut tracker = Tracker::default();
        assert_eq!(tracker.observe(&[reading("p", "w", 50.0)], &no_empty), None);
        let alert = tracker
            .observe(&[reading("p", "w", 0.0)], &no_empty)
            .expect("按阈值提醒");
        assert_eq!(alert.scene, SCENE_LOW);
        assert_eq!(alert.threshold, Some(5));
        // 已经触发过的层级不会因为开关恢复再报一次。
        let alert = tracker.observe(&[reading("p", "w", 0.0)], &Rules::default());
        assert_eq!(alert, None);

        // 阈值越界值被忽略。
        let messy = Rules {
            thresholds: vec![0, 20, 100, 20, 5],
            ..Rules::default()
        };
        assert_eq!(normalized_thresholds(&messy.thresholds), vec![5, 20]);
        let mut tracker = Tracker::default();
        assert_eq!(tracker.observe(&[reading("p", "w", 50.0)], &messy), None);
        let alert = tracker
            .observe(&[reading("p", "w", 18.0)], &messy)
            .expect("越线");
        assert_eq!(alert.threshold, Some(20));
    }

    #[test]
    fn magpie_replay_covers_baseline_crossing_empty_full_and_recovery() {
        // 两个套餐：anthropic（Session 变、Weekly 固定 90）与 openai（Weekly 变）。
        let sample = |session: f64, codex: f64| {
            format!(
                r#"{{"data": [
                   {{"provider": "anthropic", "name": "Claude", "plan": "Pro", "user": "alice@example.com",
                     "windows": [
                       {{"name": "Session (5h)", "remaining": {session}, "resetsAt": "2026-12-28T19:00:00Z"}},
                       {{"name": "Weekly (7d)", "remaining": 90, "resetsAt": "2027-01-03T09:00:00Z"}}
                     ]}},
                   {{"provider": "openai", "name": "Codex", "plan": "Plus", "user": "",
                     "windows": [{{"name": "Weekly", "remaining": {codex}}}]}}
                 ]}}"#
            )
        };
        let rules = Rules {
            full: true,
            ..Rules::default()
        };
        let mut tracker = Tracker::default();
        let mut replay = |session: f64, codex: f64| {
            let rows = parse_magpie(sample(session, codex).as_bytes()).expect("sample parses");
            tracker
                .observe(&rows, &rules)
                .map(|alert| (alert.scene, alert.threshold))
        };
        assert_eq!(replay(40.0, 90.0), None, "首次静默建基线");
        assert_eq!(replay(40.0, 90.0), None, "同值不重复");
        assert_eq!(replay(18.0, 90.0), Some((SCENE_LOW, Some(20))), "向下越线");
        assert_eq!(replay(17.0, 90.0), None, "持续低不重复");
        assert_eq!(replay(4.0, 90.0), Some((SCENE_LOW, Some(5))), "更深阈值");
        assert_eq!(replay(0.0, 90.0), Some((SCENE_EMPTY, None)), "套餐耗尽");
        assert_eq!(replay(0.0, 90.0), None);
        assert_eq!(replay(0.0, 0.0), Some((SCENE_ALL_EMPTY, None)), "全部耗尽");
        assert_eq!(replay(0.0, 0.0), None);
        assert_eq!(replay(100.0, 0.0), Some((SCENE_FULL, None)), "回满");
        assert_eq!(replay(100.0, 0.0), None);
        assert_eq!(replay(25.0, 0.0), None, "降回但仍高于阈值");
        assert_eq!(
            replay(19.0, 0.0),
            Some((SCENE_LOW, Some(20))),
            "恢复后再越线"
        );
    }

    #[test]
    fn usagebar_replay_covers_stale_error_and_recovery() {
        let sample = |session: u32, stale: bool, failed: bool| {
            format!(
                r#"{{"schema_version": 1, "entries": [
                   {{"id": "anthropic@work", "name": "anthropic · work", "display_name": "Claude · work",
                     "status": {}, "error": {}, "stale": {stale},
                     "metrics": [], "sections": [
                       {{"type": "metric", "label": "Session (5h)", "percent": {session}, "headline": "percent"}}
                     ]}},
                   {{"id": "cursor", "display_name": "Cursor", "status": "ready", "error": null, "stale": false,
                     "metrics": [], "sections": [
                       {{"type": "metric", "label": "Cursor Models", "percent": 10, "headline": "percent"}}
                     ]}}
                 ]}}"#,
                if failed { "\"error\"" } else { "\"ready\"" },
                if failed { "\"HTTP 401\"" } else { "null" },
            )
        };
        let rules = Rules::default();
        let mut tracker = Tracker::default();
        let mut replay = |session: u32, stale: bool, failed: bool| {
            let rows =
                parse_usagebar(sample(session, stale, failed).as_bytes()).expect("sample parses");
            tracker.observe(&rows, &rules).map(|alert| {
                (
                    alert.scene,
                    alert.threshold,
                    alert.reading.plan_id,
                    alert.reading.remaining,
                )
            })
        };
        // 首次：Session 已用 60% → 剩余 40%，Cursor 剩余 90%，静默建基线。
        assert_eq!(replay(60, false, false), None);
        // 已用 82% → 剩余 18%，越过 20% 阈值。
        let alert = replay(82, false, false).expect("越线提醒");
        assert_eq!(alert.0, SCENE_LOW);
        assert_eq!(alert.1, Some(20));
        assert!(alert.2.starts_with("usagebar:anthropic:u"), "{}", alert.2);
        assert_eq!(alert.3, 18.0);
        // 陈旧读数：剩余 2%，不提醒也不改状态。
        assert_eq!(replay(98, true, false), None);
        // 失败条目：整条消失，不判 0、不提醒。
        assert_eq!(replay(0, false, true), None);
        // 真实读数回到低位：按新的边沿判定，越过 5% 阈值。
        assert_eq!(
            replay(98, false, false).map(|alert| (alert.0, alert.1, alert.3)),
            Some((SCENE_LOW, Some(5), 2.0))
        );
        // 回满（已用 0%，full 关闭）不提醒。
        assert_eq!(replay(0, false, false), None);
        // 回满后再跌到低位：重新触发。
        assert_eq!(
            replay(96, false, false).map(|alert| (alert.0, alert.1)),
            Some((SCENE_LOW, Some(5)))
        );
        // 耗尽。
        assert_eq!(
            replay(100, false, false).map(|alert| alert.0),
            Some(SCENE_EMPTY)
        );
    }

    #[test]
    fn fetch_rejects_unknown_source_and_serves_magpie_fixture() {
        assert!(fetch("nope", "http://127.0.0.1:3425").is_none());
        assert!(fetch("", "http://127.0.0.1:3425").is_none());

        // 本地假 Magpie 服务：确认路径与解析结果。
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().unwrap();
        let body = MAGPIE_FIXTURE.to_owned();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buffer = [0u8; 2048];
            let read = std::io::Read::read(&mut stream, &mut buffer).unwrap_or(0);
            let request = String::from_utf8_lossy(&buffer[..read]).to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
            let _ = std::io::Write::flush(&mut stream);
            request
        });
        let rows = fetch(SOURCE_MAGPIE, &format!("http://{address}")).expect("rows");
        let request = server.join().expect("server joined");
        assert!(request.starts_with("GET /v1/magpie/quotas "), "{request}");
        assert_eq!(rows.len(), 4);

        // 非 loopback 基址不发请求，直接失败。
        assert!(fetch(SOURCE_MAGPIE, "http://example.com:3425").is_none());
    }

    #[test]
    fn run_command_reads_stdout_and_gives_up_on_failure_or_timeout() {
        let out = run_command("echo", &["{}"], Duration::from_secs(2)).expect("echo");
        assert_eq!(String::from_utf8_lossy(&out).trim(), "{}");

        // 非零退出：失败。
        assert!(run_command("false", &[], Duration::from_secs(2)).is_none());
        // 不存在的命令：失败，不 panic。
        assert!(run_command("bogus-cmd-does-not-exist", &[], Duration::from_secs(2)).is_none());

        // 超时：按限时返回，不等子进程自然结束。
        let started = Instant::now();
        let out = run_command("sleep", &["30"], Duration::from_millis(150));
        assert!(out.is_none());
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
    }
}
