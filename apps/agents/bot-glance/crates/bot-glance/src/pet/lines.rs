//! 用户台词包（M9）：本地 JSON 按场景覆盖桌宠自动生成的工作与额度台词。
//!
//! 文件格式是 `{"version": 1, "lines": {"<场景名>": "单句" | ["多句", "…"]}}`：缺项保留原逻辑，
//! 空数组让该场景静默（不出文字也不配图），提供了的场景只用用户句子，任何情况下都不把内置
//! 台词混进用户池。校验失败返回带位置的中英文可读文案，已经装上的词库保持不动；文件预览只走
//! [`validate_file`]，不碰全局状态。本模块不依赖 GTK：解析、校验、抽取与插值都是纯逻辑，
//! [`load`] 由启动与设置路径在主线程调用。

use super::pickers::{default_random, pick};
use super::status::WorkState;
use crate::i18n::{self, Locale};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

/// 唯一支持的 `version` 值。
pub const SUPPORTED_VERSION: u64 = 1;
/// 台词文件字节上限：超过直接判失败，不把大文件读进内存。
const MAX_FILE_BYTES: u64 = 64 * 1024;
/// 单个场景最多几句。
const MAX_LINES_PER_SCENE: usize = 32;
/// 单句最多几个字符（按 `char` 计）。
const MAX_LINE_CHARS: usize = 200;
/// 带百分号的模板变量：值里没写 `%` 时自动补上，用户在句子里直接写 `{remaining}` 就够了。
const PERCENT_VARIABLES: [&str; 2] = ["remaining", "threshold"];

/// 场景白名单：场景名与该场景可用的模板变量。表外的场景名与变量一律校验失败。
const SCENES: &[(&str, &[&str])] = &[
    ("work.thinking", &[]),
    ("work.working", &[]),
    ("work.result", &[]),
    ("work.waiting", &[]),
    ("work.success", &[]),
    ("work.error", &[]),
    (
        "balance.low",
        &["source", "plan", "window", "remaining", "threshold"],
    ),
    ("balance.empty", &["source", "plan", "window", "remaining"]),
    (
        "balance.all_empty",
        &["source", "plan", "window", "remaining"],
    ),
    ("balance.full", &["source", "plan", "window", "remaining"]),
    ("balance.query", &["source", "plan", "window", "remaining"]),
];

/// 五个额度场景：`balance_line` 只认这几个，其余场景名返回 `None`。
const BALANCE_SCENES: [&str; 5] = [
    "balance.low",
    "balance.empty",
    "balance.all_empty",
    "balance.full",
    "balance.query",
];

/// 一个场景的候选句（空 = 静默）与上一句（避免同场景相邻重复）。
#[derive(Clone, Debug, Default)]
struct Pool {
    lines: Vec<String>,
    last: Option<String>,
}

/// 一份通过校验的用户词库。
#[derive(Clone, Debug, Default)]
struct Lines {
    scenes: BTreeMap<&'static str, Pool>,
}

impl Lines {
    /// 抽该场景的一句并插值：`None` = 词库没有这个场景，`Some("")` = 空数组静默。
    fn render(
        &mut self,
        scene: &str,
        values: &[(&str, String)],
        rng: &mut dyn FnMut() -> f64,
    ) -> Option<String> {
        let pool = self.scenes.get_mut(scene)?;
        if pool.lines.is_empty() {
            return Some(String::new());
        }
        let picked = pick(&pool.lines, pool.last.as_deref(), rng)?.to_owned();
        pool.last = Some(picked.clone());
        Some(interpolate(&picked, values))
    }
}

/// 已装上的状态：用户词库（`None` = 没装）与内置额度台词的上一句。
#[derive(Default)]
struct Installed {
    lines: Option<Lines>,
    last_builtin: BTreeMap<String, String>,
}

fn installed() -> MutexGuard<'static, Installed> {
    static STATE: OnceLock<Mutex<Installed>> = OnceLock::new();
    STATE
        .get_or_init(|| Mutex::new(Installed::default()))
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
}

/// 工作档位对应的场景名。
pub fn work_scene(state: WorkState) -> &'static str {
    match state {
        WorkState::Thinking => "work.thinking",
        WorkState::Working => "work.working",
        WorkState::Result => "work.result",
        WorkState::Waiting => "work.waiting",
        WorkState::Success => "work.success",
        WorkState::Error => "work.error",
    }
}

/// 工作气泡台词的覆盖结果。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorkLine {
    /// 词库没装或没有这个场景：沿用素材包 / 内置台词池。
    Default,
    /// 词库给了句子，只用用户句子。
    Custom(String),
    /// 词库写了空数组：这个档位不出文字，也不配图。
    Silent,
}

/// 取工作档位的用户台词。
pub fn work_line(state: WorkState) -> WorkLine {
    match render(work_scene(state), &[]) {
        None => WorkLine::Default,
        Some(text) if text.is_empty() => WorkLine::Silent,
        Some(text) => WorkLine::Custom(text),
    }
}

/// 校验台词文件但不安装：`Ok` 表示文件可以直接用，`Err` 是带位置的中英文可读文案。
pub fn validate_file(path: &str) -> Result<(), String> {
    validate_file_in(i18n::active(), path)
}

/// 同 [`validate_file`]，显式指定语言。
pub fn validate_file_in(locale: Locale, path: &str) -> Result<(), String> {
    parse_file(locale, path).map(|_| ())
}

/// 安装台词文件；空路径表示卸载当前词库。失败时返回错误文案且不改动已装的词库。
pub fn load(path: &str) -> Result<(), String> {
    load_in(i18n::active(), path)
}

/// 同 [`load`]，显式指定语言。
pub fn load_in(locale: Locale, path: &str) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        clear();
        return Ok(());
    }
    let mut lines = parse_file(locale, trimmed)?;
    let mut state = installed();
    // 位置写回也会触发配置重读，未更改的句池继续避开上一句。
    if let Some(previous) = state.lines.as_ref() {
        for (scene, pool) in &mut lines.scenes {
            pool.last = previous.scenes.get(scene).and_then(|old| old.last.clone());
        }
    }
    state.lines = Some(lines);
    Ok(())
}

/// 卸载当前用户词库，回到素材包与内置台词。
pub fn clear() {
    installed().lines = None;
}

/// 取某场景的一句用户台词：`None` = 该场景没有覆盖（沿用原逻辑），`Some("")` = 用户要求静默。
pub fn render(scene: &str, values: &[(&str, &str)]) -> Option<String> {
    let args = percent_values(values);
    let mut state = installed();
    let mut rng = default_random;
    let lines = state.lines.as_mut()?;
    lines.render(scene, &args, &mut rng)
}

/// 内置额度台词：用户词库覆盖该场景时只用用户句子（静默返回 `None`），
/// 否则用本地化的内置台词池随机抽一句。
pub fn balance_line(scene: &str, values: &[(&str, &str)]) -> Option<String> {
    balance_line_in(i18n::active(), scene, values)
}

/// 同 [`balance_line`]，显式指定语言。
pub fn balance_line_in(locale: Locale, scene: &str, values: &[(&str, &str)]) -> Option<String> {
    if !BALANCE_SCENES.contains(&scene) {
        return None;
    }
    let args = percent_values(values);
    let mut state = installed();
    let mut rng = default_random;
    let custom = match state.lines.as_mut() {
        Some(lines) => lines.render(scene, &args, &mut rng),
        None => None,
    };
    if let Some(text) = custom {
        return (!text.is_empty()).then_some(text);
    }
    let pool = builtin_balance_pool(locale, scene, &args)?;
    let last = state.last_builtin.get(scene).cloned();
    let picked = pick(&pool, last.as_deref(), &mut rng)?.to_owned();
    state.last_builtin.insert(scene.to_owned(), picked.clone());
    Some(picked)
}

/// 内置额度台词池：每个场景多句，按当前语言渲染。
fn builtin_balance_pool(
    locale: Locale,
    scene: &str,
    args: &[(&str, String)],
) -> Option<Vec<String>> {
    let values: Vec<(&str, &str)> = args
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    let pool = match scene {
        "balance.low" => vec![
            i18n::t_args_in(locale, "pb.balance.low_1", &values),
            i18n::t_args_in(locale, "pb.balance.low_2", &values),
            i18n::t_args_in(locale, "pb.balance.low_3", &values),
        ],
        "balance.empty" => vec![
            i18n::t_args_in(locale, "pb.balance.empty_1", &values),
            i18n::t_args_in(locale, "pb.balance.empty_2", &values),
            i18n::t_args_in(locale, "pb.balance.empty_3", &values),
        ],
        "balance.all_empty" => vec![
            i18n::t_args_in(locale, "pb.balance.all_empty_1", &values),
            i18n::t_args_in(locale, "pb.balance.all_empty_2", &values),
        ],
        "balance.full" => vec![
            i18n::t_args_in(locale, "pb.balance.full_1", &values),
            i18n::t_args_in(locale, "pb.balance.full_2", &values),
        ],
        "balance.query" => vec![
            i18n::t_args_in(locale, "pb.balance.query_1", &values),
            i18n::t_args_in(locale, "pb.balance.query_2", &values),
            i18n::t_args_in(locale, "pb.balance.query_3", &values),
        ],
        _ => return None,
    };
    Some(pool)
}

/// 读文件并解析；先用 `metadata` 挡掉超大文件，再一次性读入。
fn parse_file(locale: Locale, path: &str) -> Result<Lines, String> {
    let metadata = std::fs::metadata(path).map_err(|error| read_failed(locale, path, &error))?;
    if !metadata.is_file() {
        return Err(read_failed(
            locale,
            path,
            &std::io::Error::from(std::io::ErrorKind::InvalidInput),
        ));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(i18n::t_args_in(
            locale,
            "pb.lines.file_too_large",
            &[
                ("size", &metadata.len().to_string()),
                ("max", &MAX_FILE_BYTES.to_string()),
            ],
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|error| read_failed(locale, path, &error))?;
    parse_lines(&text, locale)
}

fn read_failed(locale: Locale, path: &str, error: &std::io::Error) -> String {
    i18n::t_args_in(
        locale,
        "pb.lines.read_failed",
        &[("path", path), ("error", &error.to_string())],
    )
}

/// 解析并校验台词文本；任何不合规都返回带场景与句序的定位文案。
fn parse_lines(text: &str, locale: Locale) -> Result<Lines, String> {
    let value: Value = serde_json::from_str(text).map_err(|error| {
        i18n::t_args_in(
            locale,
            "pb.lines.invalid_json",
            &[
                ("line", &error.line().to_string()),
                ("column", &error.column().to_string()),
                ("reason", &error.to_string()),
            ],
        )
    })?;
    let Some(object) = value.as_object() else {
        return Err(i18n::t_in(locale, "pb.lines.not_object"));
    };
    let version = match object.get("version") {
        None => return Err(i18n::t_in(locale, "pb.lines.missing_version")),
        Some(version) => version,
    };
    if version.as_u64() != Some(SUPPORTED_VERSION) {
        return Err(i18n::t_args_in(
            locale,
            "pb.lines.unsupported_version",
            &[("value", &version.to_string())],
        ));
    }
    for key in object.keys() {
        if key != "version" && key != "lines" {
            return Err(i18n::t_args_in(
                locale,
                "pb.lines.unknown_top_key",
                &[("key", key.as_str())],
            ));
        }
    }
    let Some(lines_value) = object.get("lines") else {
        return Err(i18n::t_in(locale, "pb.lines.missing_lines"));
    };
    let Some(scene_map) = lines_value.as_object() else {
        return Err(i18n::t_in(locale, "pb.lines.lines_not_object"));
    };
    let mut lines = Lines::default();
    for (name, value) in scene_map {
        let Some((scene, allowed)) = scene_spec(name) else {
            return Err(i18n::t_args_in(
                locale,
                "pb.lines.unknown_scene",
                &[("scene", name.as_str()), ("scenes", &scene_names())],
            ));
        };
        let candidates = scene_lines(locale, scene, value)?;
        if candidates.len() > MAX_LINES_PER_SCENE {
            return Err(i18n::t_args_in(
                locale,
                "pb.lines.too_many_lines",
                &[
                    ("scene", scene),
                    ("count", &candidates.len().to_string()),
                    ("max", &MAX_LINES_PER_SCENE.to_string()),
                ],
            ));
        }
        for (index, line) in candidates.iter().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                return Err(i18n::t_args_in(
                    locale,
                    "pb.lines.empty_line",
                    &[("scene", scene), ("index", &(index + 1).to_string())],
                ));
            }
            let chars = line.chars().count();
            if chars > MAX_LINE_CHARS {
                return Err(i18n::t_args_in(
                    locale,
                    "pb.lines.line_too_long",
                    &[
                        ("scene", scene),
                        ("index", &(index + 1).to_string()),
                        ("count", &chars.to_string()),
                        ("max", &MAX_LINE_CHARS.to_string()),
                    ],
                ));
            }
            check_variables(locale, scene, index + 1, line, allowed)?;
        }
        lines.scenes.insert(
            scene,
            Pool {
                lines: candidates
                    .into_iter()
                    .map(|line| line.trim().to_owned())
                    .collect(),
                last: None,
            },
        );
    }
    Ok(lines)
}

/// 场景的值必须是字符串或字符串数组：字符串按单句池处理。
fn scene_lines(locale: Locale, scene: &str, value: &Value) -> Result<Vec<String>, String> {
    match value {
        Value::String(text) => Ok(vec![text.clone()]),
        Value::Array(items) => {
            let mut lines = Vec::with_capacity(items.len());
            for item in items {
                let Some(text) = item.as_str() else {
                    return Err(i18n::t_args_in(
                        locale,
                        "pb.lines.bad_scene_value",
                        &[("scene", scene)],
                    ));
                };
                lines.push(text.to_owned());
            }
            Ok(lines)
        }
        _ => Err(i18n::t_args_in(
            locale,
            "pb.lines.bad_scene_value",
            &[("scene", scene)],
        )),
    }
}

/// 逐句检查模板变量：只允许场景表里登记的名字，未闭合的花括号也判失败。
fn check_variables(
    locale: Locale,
    scene: &str,
    index: usize,
    line: &str,
    allowed: &[&str],
) -> Result<(), String> {
    let names = match scan_variables(line) {
        Ok(names) => names,
        Err(()) => {
            return Err(i18n::t_args_in(
                locale,
                "pb.lines.bad_variable",
                &[("scene", scene), ("index", &index.to_string())],
            ));
        }
    };
    for name in names {
        if allowed.contains(&name) {
            continue;
        }
        let allowed_text = if allowed.is_empty() {
            i18n::t_in(locale, "pb.lines.no_variables")
        } else {
            allowed.join(", ")
        };
        return Err(i18n::t_args_in(
            locale,
            "pb.lines.unknown_variable",
            &[
                ("scene", scene),
                ("index", &index.to_string()),
                ("variable", name),
                ("allowed", &allowed_text),
            ],
        ));
    }
    Ok(())
}

/// 取出模板里的全部 `{name}`；名字不合规或花括号未闭合返回 `Err`。
fn scan_variables(line: &str) -> Result<Vec<&str>, ()> {
    let mut names = Vec::new();
    let mut rest = line;
    while let Some(open) = rest.find('{') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            return Err(());
        };
        let name = &after_open[..close];
        if !is_variable_name(name) {
            return Err(());
        }
        names.push(name);
        rest = &after_open[close + 1..];
    }
    Ok(names)
}

fn is_variable_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn scene_spec(name: &str) -> Option<(&'static str, &'static [&'static str])> {
    SCENES
        .iter()
        .find(|(scene, _)| *scene == name)
        .map(|(scene, allowed)| (*scene, *allowed))
}

/// 校验失败时列给用户看的场景清单。
fn scene_names() -> String {
    SCENES
        .iter()
        .map(|(scene, _)| *scene)
        .collect::<Vec<&str>>()
        .join(", ")
}

/// 把变量的值补成带 `%` 的形式（`{remaining}` / `{threshold}` 只有这两个）。
fn percent_values<'a>(values: &[(&'a str, &str)]) -> Vec<(&'a str, String)> {
    values
        .iter()
        .map(|(name, value)| {
            let text = if PERCENT_VARIABLES.contains(name) && !value.ends_with('%') {
                format!("{value}%")
            } else {
                (*value).to_owned()
            };
            (*name, text)
        })
        .collect()
}

/// 把句子里已校验过的变量换成运行时值；缺值的变量原样保留，方便看出是哪一项没给。
fn interpolate(template: &str, values: &[(&str, String)]) -> String {
    let mut output = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        output.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            break;
        };
        let name = &after_open[..close];
        match values.iter().find(|(key, _)| *key == name) {
            Some((_, value)) => output.push_str(value),
            None => {
                output.push('{');
                output.push_str(name);
                output.push('}');
            }
        }
        rest = &after_open[close + 1..];
    }
    output.push_str(rest);
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, MutexGuard, OnceLock};

    const EXAMPLE_PATH: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../../docs/bot-glance/lines.example.json"
    );
    const GUIDE_PATH: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../../../docs/bot-glance/PET_LINES.md"
    );
    /// 额度场景的完整取值：验证内置台词与用户模板都用得上每一项变量。
    const BALANCE_VALUES: [(&str, &str); 5] = [
        ("source", "magpie"),
        ("plan", "Pro"),
        ("window", "5 小时"),
        ("remaining", "12"),
        ("threshold", "20"),
    ];

    /// 全局词库是进程共享的：动它的测试串行执行，进出都恢复干净。
    struct GlobalGuard {
        _lock: MutexGuard<'static, ()>,
    }

    fn global_guard() -> GlobalGuard {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        let lock = LOCK
            .get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        clear();
        GlobalGuard { _lock: lock }
    }

    impl Drop for GlobalGuard {
        fn drop(&mut self) {
            clear();
        }
    }

    fn write_temp(name: &str, contents: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "bot-glance-lines-{}-{}-{name}.json",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, contents).expect("temp lines file");
        path
    }

    /// 测试用的场景清单：把词库摊平成「场景 → 句子」，方便对比两份文件。
    fn scenes_of(lines: &Lines) -> BTreeMap<&'static str, Vec<String>> {
        lines
            .scenes
            .iter()
            .map(|(scene, pool)| (*scene, pool.lines.clone()))
            .collect()
    }

    /// 文档里的最后一个 ```json 代码块。
    fn guide_json_block() -> String {
        let text = std::fs::read_to_string(GUIDE_PATH).expect("guide exists");
        let mut blocks: Vec<String> = Vec::new();
        let mut current: Option<Vec<&str>> = None;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("```") {
                match current.take() {
                    Some(collected) => blocks.push(collected.join("\n")),
                    None => current = Some(Vec::new()),
                }
                continue;
            }
            if let Some(collected) = current.as_mut() {
                collected.push(line);
            }
        }
        blocks
            .into_iter()
            .rfind(|block| block.contains("\"lines\""))
            .expect("guide has a json example")
    }

    #[test]
    fn example_file_covers_every_scene_and_renders_without_leftovers() {
        let _guard = global_guard();
        load_in(Locale::ZhCn, EXAMPLE_PATH).expect("example lines file is valid");
        let lines = parse_file(Locale::ZhCn, EXAMPLE_PATH).expect("example parses");
        for &(scene, _) in SCENES {
            let pool = lines
                .scenes
                .get(scene)
                .unwrap_or_else(|| panic!("示例文件缺少场景 {scene}"));
            assert!(!pool.lines.is_empty(), "示例场景 {scene} 不该是空的");
            let text = render(scene, &BALANCE_VALUES).expect("示例提供该场景");
            assert!(!text.trim().is_empty(), "{scene} 渲染出空文本");
            assert!(
                !text.contains('{'),
                "{scene} 渲染后还有没换掉的变量：{text}"
            );
        }
        // 工作场景不该因为多了额度变量而报错（变量表按场景校验）。
        let working = render("work.working", &BALANCE_VALUES).expect("work.working");
        assert!(!working.contains("Pro"));
    }

    #[test]
    fn guide_example_matches_the_example_file() {
        let expected = parse_lines(
            &std::fs::read_to_string(EXAMPLE_PATH).expect("example file"),
            Locale::ZhCn,
        )
        .expect("example parses");
        let guide = parse_lines(&guide_json_block(), Locale::ZhCn).expect("guide example parses");
        assert_eq!(scenes_of(&guide), scenes_of(&expected));
    }

    #[test]
    fn render_separates_missing_scene_from_silenced_scene() {
        let _guard = global_guard();
        assert_eq!(render("work.working", &[]), None, "没装词库时一律缺省");
        let path = write_temp("silent", r#"{"version":1,"lines":{"work.working":[]}}"#);
        load_in(Locale::ZhCn, &path.to_string_lossy()).expect("silent pool loads");
        assert_eq!(render("work.working", &[]), Some(String::new()));
        assert_eq!(render("work.thinking", &[]), None, "缺项保持缺省");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn render_picks_randomly_and_skips_the_previous_line() {
        let _guard = global_guard();
        let path = write_temp(
            "pool",
            r#"{"version":1,"lines":{"work.working":["一","二","三"]}}"#,
        );
        load_in(Locale::ZhCn, &path.to_string_lossy()).expect("pool loads");
        let mut picks = Vec::new();
        let mut previous: Option<String> = None;
        for _ in 0..30 {
            let text = render("work.working", &[]).expect("work.working installed");
            assert_ne!(Some(&text), previous.as_ref(), "相邻两句不能相同");
            previous = Some(text.clone());
            picks.push(text);
        }
        let distinct: std::collections::BTreeSet<&String> = picks.iter().collect();
        assert!(distinct.len() > 1, "随机池应当抽到不止一句：{picks:?}");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn render_interpolates_values_and_adds_the_percent_sign() {
        let _guard = global_guard();
        let path = write_temp(
            "interpolate",
            r#"{"version":1,"lines":{"balance.low":"{plan} 的 {window} 只剩 {remaining}，阈值 {threshold}"}}"#,
        );
        load_in(Locale::ZhCn, &path.to_string_lossy()).expect("template loads");
        assert_eq!(
            render(
                "balance.low",
                &[
                    ("plan", "Pro"),
                    ("window", "5 小时"),
                    ("remaining", "12"),
                    ("threshold", "20%"),
                ],
            )
            .as_deref(),
            Some("Pro 的 5 小时 只剩 12%，阈值 20%")
        );
        // 缺值时保留变量原样，方便看出哪一项没给。
        assert_eq!(
            render("balance.low", &[("plan", "Pro")]).as_deref(),
            Some("Pro 的 {window} 只剩 {remaining}，阈值 {threshold}")
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn invalid_files_are_rejected_with_a_located_message() {
        let cases: [(&str, &str, &str); 15] = [
            (r#"{"lines":{"work.working":["x"]}}"#, "version", "version"),
            (
                r#"{"version":2,"lines":{}}"#,
                "不支持 version 2",
                "unsupported version 2",
            ),
            (
                r#"{"version":1}"#,
                "缺少 lines 对象",
                "lines object is missing",
            ),
            (
                r#"[]"#,
                "顶层必须是 JSON 对象",
                "top level must be a JSON object",
            ),
            (
                r#"{"version":1,"lines":[]}"#,
                "lines 必须是对象",
                "lines must be an object",
            ),
            (
                r#"{"version":1,"extra":1,"lines":{}}"#,
                "未知字段 extra",
                "unknown top-level field extra",
            ),
            (
                r#"{"version":1,"lines":{"work.works":["x"]}}"#,
                "未知场景 work.works",
                "unknown scene work.works",
            ),
            (
                r#"{"version":1,"lines":{"work.working":7}}"#,
                "场景 work.working 的值必须是字符串或字符串数组",
                "the value of scene work.working must be a string",
            ),
            (
                r#"{"version":1,"lines":{"work.working":["x",1]}}"#,
                "场景 work.working 的值必须是字符串或字符串数组",
                "the value of scene work.working must be a string",
            ),
            (
                r#"{"version":1,"lines":{"work.working":["好",""]}}"#,
                "场景 work.working 第 2 句是空字符串",
                "scene work.working line 2 is an empty string",
            ),
            (
                r#"{"version":1,"lines":{"work.working":["{plan}"]}}"#,
                "场景 work.working 第 1 句用了未知变量 plan",
                "scene work.working line 1 uses unknown variable plan",
            ),
            (
                r#"{"version":1,"lines":{"balance.low":["{plan} {oops}"]}}"#,
                "未知变量 oops",
                "unknown variable oops",
            ),
            (
                r#"{"version":1,"lines":{"work.working":["{plan"]}}"#,
                "第 1 句的变量写法不对",
                "line 1 has a malformed variable",
            ),
            (
                r#"{"version":1,"lines":{"work.working":["{Plan}"]}}"#,
                "第 1 句的变量写法不对",
                "line 1 has a malformed variable",
            ),
            (
                r#"{"version":1,"lines":{"work.working":["{"#,
                "不是有效 JSON",
                "not valid JSON",
            ),
        ];
        for (text, zh_needle, en_needle) in cases {
            let zh = parse_lines(text, Locale::ZhCn).expect_err("应当判为不合法");
            assert!(zh.contains(zh_needle), "zh 文案 {zh:?} 缺少 {zh_needle:?}");
            let en = parse_lines(text, Locale::En).expect_err("应当判为不合法");
            assert!(en.contains(en_needle), "en 文案 {en:?} 缺少 {en_needle:?}");
        }
    }

    #[test]
    fn limits_are_enforced_for_size_count_and_length() {
        let too_many = format!(
            r#"{{"version":1,"lines":{{"work.working":[{}]}}}}"#,
            (0..=MAX_LINES_PER_SCENE)
                .map(|index| format!("\"第{index}句\""))
                .collect::<Vec<String>>()
                .join(",")
        );
        let message = parse_lines(&too_many, Locale::ZhCn).expect_err("句数超限");
        assert!(message.contains("最多 32 句"), "{message}");

        let too_long = format!(
            r#"{{"version":1,"lines":{{"work.working":["{}"]}}}}"#,
            "长".repeat(MAX_LINE_CHARS + 1)
        );
        let message = parse_lines(&too_long, Locale::ZhCn).expect_err("单句超长");
        assert!(message.contains("最多 200 个"), "{message}");

        let big = write_temp("big", &" ".repeat(MAX_FILE_BYTES as usize + 1));
        let message = validate_file_in(Locale::ZhCn, &big.to_string_lossy()).expect_err("过大");
        assert!(message.contains("超过上限"), "{message}");
        let _ = std::fs::remove_file(big);

        let missing = std::env::temp_dir().join("bot-glance-lines-does-not-exist.json");
        let message =
            validate_file_in(Locale::ZhCn, &missing.to_string_lossy()).expect_err("读不到");
        assert!(message.contains("无法读取台词文件"), "{message}");
    }

    #[test]
    fn validate_does_not_install_and_failed_load_keeps_the_previous_pool() {
        let _guard = global_guard();
        let good = write_temp("good", r#"{"version":1,"lines":{"work.working":"好"}}"#);
        let bad = write_temp(
            "bad",
            r#"{"version":1,"lines":{"work.working":["{plan}"]}}"#,
        );
        assert!(validate_file_in(Locale::ZhCn, &good.to_string_lossy()).is_ok());
        assert_eq!(render("work.working", &[]), None, "校验不安装词库");

        assert!(load_in(Locale::ZhCn, &good.to_string_lossy()).is_ok());
        assert_eq!(render("work.working", &[]).as_deref(), Some("好"));

        let message = load_in(Locale::ZhCn, &bad.to_string_lossy()).expect_err("坏文件装不上");
        assert!(message.contains("未知变量 plan"), "{message}");
        assert_eq!(
            render("work.working", &[]).as_deref(),
            Some("好"),
            "失败时保留已装词库"
        );

        // 空路径等于卸载。
        load_in(Locale::ZhCn, "  ").expect("空路径清空词库");
        assert_eq!(render("work.working", &[]), None);

        let _ = std::fs::remove_file(good);
        let _ = std::fs::remove_file(bad);
    }

    #[test]
    fn balance_line_prefers_the_user_pool_then_falls_back_to_builtin() {
        let _guard = global_guard();
        let values = [
            ("plan", "Pro"),
            ("window", "5 小时"),
            ("remaining", "12"),
            ("threshold", "20"),
        ];
        let builtin = balance_line_in(Locale::ZhCn, "balance.low", &values).expect("内置台词");
        assert!(builtin.contains("Pro"), "{builtin}");
        assert!(builtin.contains("5 小时"), "{builtin}");
        assert!(builtin.contains("12%"), "{builtin}");
        assert!(!builtin.contains('{'), "{builtin}");
        let english = balance_line_in(Locale::En, "balance.low", &values).expect("en builtin");
        assert_ne!(english, builtin);
        assert!(english.contains("12%"), "{english}");

        // 用户只覆盖了 low：low 用用户句子，其它场景仍然走内置台词，两者不混。
        let path = write_temp(
            "balance",
            r#"{"version":1,"lines":{"balance.low":"{plan} 快没了（{remaining}）"}}"#,
        );
        load_in(Locale::ZhCn, &path.to_string_lossy()).expect("balance override loads");
        assert_eq!(
            balance_line_in(Locale::ZhCn, "balance.low", &values).as_deref(),
            Some("Pro 快没了（12%）")
        );
        assert!(balance_line_in(Locale::ZhCn, "balance.query", &values)
            .expect("query builtin")
            .contains("Pro"));

        // 空数组静默：不显示文字。
        let silent = write_temp(
            "balance-silent",
            r#"{"version":1,"lines":{"balance.low":[]}}"#,
        );
        load_in(Locale::ZhCn, &silent.to_string_lossy()).expect("silent balance loads");
        assert_eq!(balance_line_in(Locale::ZhCn, "balance.low", &values), None);

        // 非额度场景不进这条路径。
        assert_eq!(balance_line_in(Locale::ZhCn, "work.working", &values), None);
        assert_eq!(balance_line_in(Locale::ZhCn, "balance.nope", &values), None);

        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(silent);
    }

    #[test]
    fn builtin_balance_lines_are_plural_warm_and_variable_complete() {
        for locale in Locale::SUPPORTED {
            for scene in BALANCE_SCENES {
                let args = percent_values(&BALANCE_VALUES);
                let pool = builtin_balance_pool(locale, scene, &args).expect("内置额度台词池");
                assert!(pool.len() >= 2, "{}/{scene} 应有多条候选", locale.id());
                for line in &pool {
                    assert!(!line.trim().is_empty(), "{}/{scene} 出现空句", locale.id());
                    assert!(
                        !line.contains('{'),
                        "{}/{scene} 有没换掉的变量：{line}",
                        locale.id()
                    );
                }
                if scene == "balance.low" {
                    assert!(
                        pool.iter()
                            .all(|line| line.contains("12%") && line.contains("Pro")),
                        "低额台词要说清套餐与剩余：{pool:?}"
                    );
                }
            }
        }
        // 额度场景表与白名单一致，别出现写了却进不去的场景。
        for scene in BALANCE_SCENES {
            assert!(SCENES.iter().any(|(name, _)| *name == scene), "{scene}");
            assert!(scene.starts_with("balance."));
        }
    }

    #[test]
    fn work_line_maps_every_state_to_its_scene() {
        let _guard = global_guard();
        let expected = [
            (WorkState::Thinking, "work.thinking"),
            (WorkState::Working, "work.working"),
            (WorkState::Result, "work.result"),
            (WorkState::Waiting, "work.waiting"),
            (WorkState::Success, "work.success"),
            (WorkState::Error, "work.error"),
        ];
        for (state, scene) in expected {
            assert_eq!(work_scene(state), scene);
            assert_eq!(work_line(state), WorkLine::Default, "没装词库时一律缺省");
        }

        let path = write_temp(
            "work",
            r#"{"version":1,"lines":{"work.working":["自定义干活台词"],"work.error":[]}}"#,
        );
        load_in(Locale::ZhCn, &path.to_string_lossy()).expect("work override loads");
        assert_eq!(
            work_line(WorkState::Working),
            WorkLine::Custom("自定义干活台词".to_owned())
        );
        assert_eq!(work_line(WorkState::Error), WorkLine::Silent);
        assert_eq!(work_line(WorkState::Thinking), WorkLine::Default);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn scenes_without_variables_reject_any_placeholder() {
        for (scene, allowed) in SCENES {
            if scene.starts_with("work.") {
                assert!(allowed.is_empty(), "{scene} 不该声明变量");
            }
        }
        let message = parse_lines(
            r#"{"version":1,"lines":{"work.thinking":["想想 {source}"]}}"#,
            Locale::ZhCn,
        )
        .expect_err("工作场景不接受变量");
        assert!(message.contains("可用变量：无"), "{message}");
    }
}
