//! 右键菜单纯逻辑：菜单树构建、白名单过滤、睡眠闸门、动作分发与原生子集菜单。
//!
//! 移植自 dsh-pet `shared/menu/*` 与 `client/pet/menu-actions.ts`；GTK 模型构建在
//! `src/pet/mod.rs` 里按这些节点拼装。原生菜单只构建本地有实现的项，其余上游协议项保留
//! 纯函数与测试但不进入运行菜单。

use super::config::{Animations, Display, EventSlot, Facing};
use super::download::DSH_PET_VERSION;
use super::flow::MoveOutcome;
use crate::i18n;
use serde_json::Value;

/// 上游菜单一级顺序（稳定键）。
pub const MENU_ORDER: [&str; 15] = [
    "open-site",
    "show-balance",
    "balance-list",
    "show-environment",
    "todo",
    "note",
    "whisper",
    "chat",
    "meme",
    "sleep",
    "anim",
    "display",
    "reload",
    "home",
    "more",
];

/// 属性署名的完整文案（关于菜单、README、设置页共用口径）；版本号统一取 [`DSH_PET_VERSION`]。
pub fn about_text() -> String {
    i18n::t_args(
        "pa.about.attribution",
        &[
            ("version", DSH_PET_VERSION),
            ("url", "https://github.com/PC2005-cloud/dsh-pet"),
        ],
    )
}

/// 菜单叶子可选动作。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum MenuAction {
    OpenSite,
    ShowBalance,
    ShowBalanceProvider,
    ShowEnvironment,
    Whisper,
    Chat,
    Meme,
    Todo,
    Note,
    Home,
    Reload,
    SetDisplay,
    Sleep,
    Wake,
    ThirdParty,
    OpenMain,
    Prompt,
    BigBang,
    NewChat,
    Reconnect,
    Settings,
    About,
    Quit,
}

impl MenuAction {
    /// 配置白名单使用的稳定键（`wake` 归一成 `sleep` 在 [`menu_key_of`] 处理）。
    pub fn key(self) -> &'static str {
        match self {
            Self::OpenSite => "open-site",
            Self::ShowBalance => "show-balance",
            Self::ShowBalanceProvider => "show-balance-provider",
            Self::ShowEnvironment => "show-environment",
            Self::Whisper => "whisper",
            Self::Chat => "chat",
            Self::Meme => "meme",
            Self::Todo => "todo",
            Self::Note => "note",
            Self::Home => "home",
            Self::Reload => "reload",
            Self::SetDisplay => "set-display",
            Self::Sleep => "sleep",
            Self::Wake => "wake",
            Self::ThirdParty => "third-party",
            Self::OpenMain => "open-main",
            Self::Prompt => "prompt",
            Self::BigBang => "big-bang",
            Self::NewChat => "new-chat",
            Self::Reconnect => "reconnect",
            Self::Settings => "settings",
            Self::About => "about",
            Self::Quit => "quit",
        }
    }
}

/// 菜单叶子。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuLeaf {
    pub label: String,
    pub anim: Option<String>,
    pub action: Option<MenuAction>,
    pub hint: Option<String>,
    pub image: Option<String>,
    pub provider: Option<String>,
    pub owner: Option<String>,
    pub display: Option<Display>,
    pub thumb: Option<String>,
}

impl MenuLeaf {
    /// 只有动画名的叶子。
    pub fn anim(name: &str) -> Self {
        Self {
            label: name.to_owned(),
            anim: Some(name.to_owned()),
            action: None,
            hint: None,
            image: None,
            provider: None,
            owner: None,
            display: None,
            thumb: None,
        }
    }

    /// 只有内置动作的叶子。
    pub fn action(label: &str, action: MenuAction) -> Self {
        Self {
            label: label.to_owned(),
            anim: None,
            action: Some(action),
            hint: None,
            image: None,
            provider: None,
            owner: None,
            display: None,
            thumb: None,
        }
    }
}

/// 一级分支稳定 id。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum MenuBranchId {
    Anim,
    Meme,
    Display,
    More,
    BalanceList,
}

impl MenuBranchId {
    fn key(self) -> &'static str {
        match self {
            Self::Anim => "anim",
            Self::Meme => "meme",
            Self::Display => "display",
            Self::More => "more",
            Self::BalanceList => "balance-list",
        }
    }
}

/// 菜单节点：叶子或带子节点的分支。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuNode {
    Leaf(MenuLeaf),
    Branch {
        id: Option<MenuBranchId>,
        label: String,
        children: Vec<MenuNode>,
    },
}

impl MenuNode {
    fn subtree_label(&self) -> &str {
        match self {
            Self::Leaf(leaf) => &leaf.label,
            Self::Branch { label, .. } => label,
        }
    }
}

/// 一级配置里的节点键：叶子取 `action`（`wake` 归一为 `sleep`），分支取 `id` 或 `label`。
pub fn menu_key_of(node: &MenuNode) -> Option<String> {
    match node {
        MenuNode::Branch { id, label, .. } => {
            Some(id.map_or_else(|| label.clone(), |id| id.key().to_owned()))
        }
        MenuNode::Leaf(leaf) => {
            let action = leaf.action?;
            let key = if action == MenuAction::Wake {
                "sleep"
            } else {
                action.key()
            };
            Some(key.to_owned())
        }
    }
}

/// 按条目级 `menu` 白名单裁一级菜单：缺省或空数组原样返回；未知键忽略、重复只认第一次；
/// 一个都没命中返回空数组（调用方据此不弹菜单）。
pub fn apply_menu_config(tree: Vec<MenuNode>, menu: Option<&[String]>) -> Vec<MenuNode> {
    let Some(menu) = menu.filter(|items| !items.is_empty()) else {
        return tree;
    };
    let mut by_key: Vec<(String, MenuNode)> = Vec::new();
    for node in &tree {
        if let Some(key) = menu_key_of(node) {
            if !by_key.iter().any(|(existing, _)| existing == &key) {
                by_key.push((key, node.clone()));
            }
        }
    }
    let mut out = Vec::new();
    let mut taken: Vec<String> = Vec::new();
    for raw in menu {
        let key = raw.trim();
        if key.is_empty() || taken.iter().any(|existing| existing == key) {
            continue;
        }
        taken.push(key.to_owned());
        if let Some((_, node)) = by_key.iter().find(|(existing, _)| existing == key) {
            out.push(node.clone());
        }
    }
    out
}

fn event_label(key: &str) -> String {
    match key {
        "balance" => i18n::t("pa.menu.event.balance"),
        "whisper" => i18n::t("pa.menu.event.whisper"),
        "workStatus" => i18n::t("pa.menu.event.work_status"),
        _ => key.to_owned(),
    }
}

/// 由成品 animations 推导「动作」分支：待机/转向/拖拽/点击回应/移动、随机分类、事件档位。
pub fn build_menu_tree(animations: &Animations) -> Vec<MenuNode> {
    let mut groups: Vec<MenuNode> = Vec::new();
    let pools: [(String, Vec<&str>); 5] = [
        (
            i18n::t("pa.menu.pool.idle"),
            animations.idle.iter().map(String::as_str).collect(),
        ),
        (
            i18n::t("pa.menu.pool.turn"),
            animations.turn.iter().map(String::as_str).collect(),
        ),
        (
            i18n::t("pa.menu.pool.drag"),
            animations.drag.iter().map(String::as_str).collect(),
        ),
        (
            i18n::t("pa.menu.pool.clicks"),
            animations.clicks.iter().map(String::as_str).collect(),
        ),
        (
            i18n::t("pa.menu.pool.moves"),
            animations
                .moves
                .actions
                .iter()
                .map(|action| action.name.as_str())
                .collect(),
        ),
    ];
    for (label, pool) in pools {
        if !pool.is_empty() {
            groups.push(MenuNode::Branch {
                id: None,
                label,
                children: pool
                    .into_iter()
                    .map(|name| MenuNode::Leaf(MenuLeaf::anim(name)))
                    .collect(),
            });
        }
    }
    for category in animations
        .categories
        .iter()
        .filter(|category| !category.actions.is_empty())
    {
        groups.push(MenuNode::Branch {
            id: None,
            label: category.id.clone(),
            children: category
                .actions
                .iter()
                .map(|name| MenuNode::Leaf(MenuLeaf::anim(name)))
                .collect(),
        });
    }
    for (key, pool) in &animations.events {
        let mut names: Vec<&str> = Vec::new();
        for slot in pool {
            match slot {
                EventSlot::One(name) => names.push(name.as_str()),
                EventSlot::Many(items) => names.extend(items.iter().map(String::as_str)),
            }
        }
        if !names.is_empty() {
            groups.push(MenuNode::Branch {
                id: None,
                label: event_label(key),
                children: names
                    .into_iter()
                    .map(|name| MenuNode::Leaf(MenuLeaf::anim(name)))
                    .collect(),
            });
        }
    }
    if groups.is_empty() {
        return Vec::new();
    }
    vec![MenuNode::Branch {
        id: Some(MenuBranchId::Anim),
        label: i18n::t("pa.menu.anim"),
        children: groups,
    }]
}

/// 动画是否属于 `noMirror` 分类（文字类点播前强制朝左）。
pub fn is_no_mirror_animation(categories: &[super::config::Category], anim: &str) -> bool {
    categories
        .iter()
        .any(|category| category.no_mirror && category.actions.iter().any(|name| name == anim))
}

/// 睡着时仍放行的菜单动作：上游六项白名单 + 原生维护类动作。
pub fn is_sleep_allowed_action(action: Option<&MenuAction>) -> bool {
    matches!(
        action,
        Some(
            MenuAction::Sleep
                | MenuAction::Wake
                | MenuAction::Home
                | MenuAction::SetDisplay
                | MenuAction::Reload
                | MenuAction::ThirdParty
                | MenuAction::OpenMain
                | MenuAction::Prompt
                | MenuAction::BigBang
                | MenuAction::NewChat
                | MenuAction::Reconnect
                | MenuAction::Settings
                | MenuAction::About
                | MenuAction::Quit
        )
    )
}

/// 睡着且未持锁、动作不在白名单时应当拒绝（并弹拒绝台词）。
pub fn sleep_blocked(leaf: &MenuLeaf, sleeping: bool, locked: bool) -> bool {
    sleeping && !locked && !is_sleep_allowed_action(leaf.action.as_ref())
}

/// 第三方菜单项快照条目。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MenuMoreItem {
    pub owner: String,
    pub label: String,
}

/// 渲染端身份（第三方菜单过滤）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Surface {
    Web,
    Desktop,
}

/// 四个显示位置及顺序（与设置页下拉框同一套取值）。
pub const DISPLAY_ORDER: [Display; 4] =
    [Display::Web, Display::Desktop, Display::Both, Display::None];

/// 「显示位置」子菜单：四文案 + 1 键..4 键提示。
pub fn display_menu_branch() -> MenuNode {
    let leaves = DISPLAY_ORDER
        .into_iter()
        .enumerate()
        .map(|(index, display)| {
            let label = match display {
                Display::Web => i18n::t("pa.menu.display.web"),
                Display::Desktop => i18n::t("pa.menu.display.desktop"),
                Display::Both => i18n::t("pa.menu.display.both"),
                Display::None => i18n::t("pa.menu.display.none"),
            };
            let mut leaf = MenuLeaf::action(&label, MenuAction::SetDisplay);
            leaf.display = Some(display);
            let key = (index + 1).to_string();
            leaf.hint = Some(i18n::t_args("pa.menu.display.hint_key", &[("key", &key)]));
            MenuNode::Leaf(leaf)
        })
        .collect();
    MenuNode::Branch {
        id: Some(MenuBranchId::Display),
        label: i18n::t("pa.menu.display"),
        children: leaves,
    }
}

/// 从 /state 的 `sections.menu.items` 读取本端范围内的第三方菜单项。
pub fn read_menu_items(data: &Value, surface: Surface) -> Vec<MenuMoreItem> {
    let Some(root) = data.as_object() else {
        return Vec::new();
    };
    let Some(items) = root.get("items").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        let Some(record) = item.as_object() else {
            continue;
        };
        let target = match record.get("target").and_then(Value::as_str) {
            Some("web") => Surface::Web,
            Some("desktop") => Surface::Desktop,
            Some("both") => {
                // 识别为 both 时两端都收；下面用统一比较处理。
                let owner = record.get("owner").and_then(Value::as_str);
                let label = record.get("label").and_then(Value::as_str);
                if let (Some(owner), Some(label)) = (owner, label) {
                    if !owner.is_empty() && !label.is_empty() {
                        out.push(MenuMoreItem {
                            owner: owner.to_owned(),
                            label: label.to_owned(),
                        });
                    }
                }
                continue;
            }
            _ => {
                // target 缺失或非法按 both 处理。
                let owner = record.get("owner").and_then(Value::as_str);
                let label = record.get("label").and_then(Value::as_str);
                if let (Some(owner), Some(label)) = (owner, label) {
                    if !owner.is_empty() && !label.is_empty() {
                        out.push(MenuMoreItem {
                            owner: owner.to_owned(),
                            label: label.to_owned(),
                        });
                    }
                }
                continue;
            }
        };
        if target != surface {
            continue;
        }
        let owner = record.get("owner").and_then(Value::as_str);
        let label = record.get("label").and_then(Value::as_str);
        if let (Some(owner), Some(label)) = (owner, label) {
            if !owner.is_empty() && !label.is_empty() {
                out.push(MenuMoreItem {
                    owner: owner.to_owned(),
                    label: label.to_owned(),
                });
            }
        }
    }
    out
}

/// 「更多」分支：label 唯一直接平铺，重名按 owner 收进子菜单；空列表返回 `None`。
pub fn build_more_branch(items: &[MenuMoreItem]) -> Option<MenuNode> {
    if items.is_empty() {
        return None;
    }
    let count = |label: &str| items.iter().filter(|item| item.label == label).count();
    let mut children: Vec<MenuNode> = Vec::new();
    let mut owner_branches: Vec<(String, usize)> = Vec::new();
    for item in items {
        let leaf = MenuLeaf {
            label: item.label.clone(),
            anim: None,
            action: Some(MenuAction::ThirdParty),
            hint: None,
            image: None,
            provider: None,
            owner: Some(item.owner.clone()),
            display: None,
            thumb: None,
        };
        if count(&item.label) == 1 {
            children.push(MenuNode::Leaf(leaf));
            continue;
        }
        if let Some((_, index)) = owner_branches
            .iter()
            .find(|(owner, _)| owner == &item.owner)
        {
            if let Some(MenuNode::Branch { children, .. }) = children.get_mut(*index) {
                children.push(MenuNode::Leaf(leaf));
            }
            continue;
        }
        let index = children.len();
        owner_branches.push((item.owner.clone(), index));
        children.push(MenuNode::Branch {
            id: None,
            label: item.owner.clone(),
            children: vec![MenuNode::Leaf(leaf)],
        });
    }
    if children.is_empty() {
        return None;
    }
    Some(MenuNode::Branch {
        id: Some(MenuBranchId::More),
        label: i18n::t("pa.menu.more"),
        children,
    })
}

/// 余额服务商条目（「查询列表」子菜单）。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BalanceProvider {
    pub id: String,
    pub name: String,
}

/// 「查询列表」子菜单：没有服务商时返回 `None`。
pub fn balance_providers_branch(providers: &[BalanceProvider]) -> Option<MenuNode> {
    if providers.is_empty() {
        return None;
    }
    let children = providers
        .iter()
        .map(|provider| {
            let mut leaf = MenuLeaf::action(&provider.name, MenuAction::ShowBalanceProvider);
            leaf.provider = Some(provider.id.clone());
            MenuNode::Leaf(leaf)
        })
        .collect();
    Some(MenuNode::Branch {
        id: Some(MenuBranchId::BalanceList),
        label: i18n::t("pa.menu.balance_list"),
        children,
    })
}

/// 配图分组输入（条目级配置）。
#[derive(Clone, Debug, Default)]
pub struct MemeGroupSource {
    pub memes: Vec<(String, String)>,
    pub chat_image_enabled: Option<bool>,
    pub chat_image_limit: Option<f64>,
}

/// 配图两组名称：对话可用与其余。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MemeGroups {
    pub chat: Vec<String>,
    pub other: Vec<String>,
}

/// 按配置把可用图分成对话组与其余组：描述空不算可用；开关缺省按关；上限 0/负/非有限不限。
pub fn group_memes(source: &MemeGroupSource) -> MemeGroups {
    let names: Vec<String> = source
        .memes
        .iter()
        .filter(|(name, desc)| !name.trim().is_empty() && !desc.trim().is_empty())
        .map(|(name, _)| name.clone())
        .collect();
    let limit = source.chat_image_limit.map(f64::floor);
    let unlimited = match limit {
        None => true,
        Some(value) if !value.is_finite() || value <= 0.0 => true,
        Some(_) => false,
    };
    let take = if source.chat_image_enabled != Some(true) {
        0
    } else if unlimited {
        names.len()
    } else {
        limit.map_or(names.len(), |value| (value as usize).min(names.len()))
    };
    MemeGroups {
        chat: names[..take].to_vec(),
        other: names[take..].to_vec(),
    }
}

fn encode_uri_component(input: &str) -> String {
    let mut out = String::new();
    for byte in input.bytes() {
        let allowed = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            );
        if allowed {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// 表情包图片地址：`<前缀>/pic/memes/<素材根>/<名称>.png`。
pub fn meme_thumb_url(base_url: &str, asset_root: Option<&str>, name: &str) -> String {
    let root = asset_root
        .filter(|value| !value.trim().is_empty())
        .unwrap_or("main");
    format!(
        "{base_url}/pic/memes/{}/{}.png",
        encode_uri_component(root),
        encode_uri_component(name)
    )
}

/// 「配图」分支：没有可用图返回 `None`。
pub fn build_meme_branch(
    source: &MemeGroupSource,
    thumb_of: Option<&dyn Fn(&str) -> String>,
) -> Option<MenuNode> {
    let groups = group_memes(source);
    let leaf = |name: &str| {
        MenuNode::Leaf(MenuLeaf {
            label: name.to_owned(),
            anim: None,
            action: Some(MenuAction::Whisper),
            hint: None,
            image: Some(name.to_owned()),
            provider: None,
            owner: None,
            display: None,
            thumb: thumb_of.map(|thumb| thumb(name)),
        })
    };
    let mut children = Vec::new();
    if !groups.chat.is_empty() {
        children.push(MenuNode::Branch {
            id: None,
            label: i18n::t("pa.menu.meme.chat"),
            children: groups.chat.iter().map(|name| leaf(name)).collect(),
        });
    }
    if !groups.other.is_empty() {
        children.push(MenuNode::Branch {
            id: None,
            label: i18n::t("pa.menu.meme.other"),
            children: groups.other.iter().map(|name| leaf(name)).collect(),
        });
    }
    if children.is_empty() {
        return None;
    }
    Some(MenuNode::Branch {
        id: Some(MenuBranchId::Meme),
        label: i18n::t("pa.menu.meme"),
        children,
    })
}

/// 原生「配图」入口：上游是带缩略图的子菜单，原生换成打开本地表情包缩略图面板
/// （`GtkPopoverMenu` 只支持主题图标名，画不了本地 png 缩略图）。没有可用表情包时返回 `None`。
pub fn meme_menu_leaf(has_memes: bool) -> Option<MenuNode> {
    has_memes.then(|| MenuNode::Leaf(MenuLeaf::action(&i18n::t("pa.menu.meme"), MenuAction::Meme)))
}

/// 原生菜单命令：由 `PetInstance` 执行。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MenuCommand {
    FaceLeft,
    StopMotion,
    PlayOnce(String),
    TryMove(String),
    /// 打开本地表情包缩略图面板。
    OpenMemePicker,
    /// 点播一张表情包：说话气泡显示图片（本地 `memes/<名称>.png`）。
    ShowMeme(String),
    Sleep,
    Wake,
    Home,
    Reload,
    OpenMain,
    Prompt,
    BigBang,
    NewChat,
    Reconnect,
    ShowBalance,
    OpenSettings,
    About,
    Quit,
}

/// 菜单动作分发：睡眠闸门 → 内置动作 / 动画点播。
///
/// 原生不支持的 HTTP 协议动作不发命令；移动类动画只发 [`MenuCommand::TryMove`]，
/// 调用方用 [`resolve_move_outcome`] 处理占用与挪不动。
pub fn dispatch_menu_action(
    leaf: &MenuLeaf,
    keep_facing: bool,
    facing: Facing,
    anims: &Animations,
    sleeping: bool,
    locked: bool,
) -> Vec<MenuCommand> {
    if sleep_blocked(leaf, sleeping, locked) {
        return Vec::new();
    }
    if let Some(action) = leaf.action {
        return match action {
            MenuAction::Sleep => vec![MenuCommand::Sleep],
            MenuAction::Wake => vec![MenuCommand::Wake],
            MenuAction::Home => vec![MenuCommand::Home],
            MenuAction::Reload => vec![MenuCommand::Reload],
            MenuAction::OpenMain => vec![MenuCommand::OpenMain],
            MenuAction::Prompt => vec![MenuCommand::Prompt],
            MenuAction::BigBang => vec![MenuCommand::BigBang],
            MenuAction::NewChat => vec![MenuCommand::NewChat],
            MenuAction::Reconnect => vec![MenuCommand::Reconnect],
            MenuAction::ShowBalance => vec![MenuCommand::ShowBalance],
            MenuAction::Settings => vec![MenuCommand::OpenSettings],
            MenuAction::About => vec![MenuCommand::About],
            MenuAction::Quit => vec![MenuCommand::Quit],
            MenuAction::Meme => vec![MenuCommand::OpenMemePicker],
            MenuAction::Whisper => match leaf
                .image
                .as_deref()
                .map(str::trim)
                .filter(|image| !image.is_empty())
            {
                Some(image) => vec![MenuCommand::ShowMeme(image.to_owned())],
                None => Vec::new(),
            },
            MenuAction::OpenSite
            | MenuAction::ShowBalanceProvider
            | MenuAction::ShowEnvironment
            | MenuAction::Chat
            | MenuAction::Todo
            | MenuAction::Note
            | MenuAction::SetDisplay
            | MenuAction::ThirdParty => Vec::new(),
        };
    }
    let Some(anim) = leaf.anim.as_deref() else {
        return Vec::new();
    };
    let mut commands = Vec::new();
    if !keep_facing && facing == Facing::Right && is_no_mirror_animation(&anims.categories, anim) {
        commands.push(MenuCommand::FaceLeft);
    }
    if anims.moves.actions.iter().any(|action| action.name == anim) {
        commands.push(MenuCommand::TryMove(anim.to_owned()));
    } else {
        commands.push(MenuCommand::StopMotion);
        commands.push(MenuCommand::PlayOnce(anim.to_owned()));
    }
    commands
}

/// 移动类点播的后续命令：占用中不换源；挪不动退化为停运动后纯播放；成功由走位接管。
pub fn resolve_move_outcome(outcome: &MoveOutcome, anim: &str) -> Vec<MenuCommand> {
    match outcome {
        MoveOutcome::Busy | MoveOutcome::Ok(_) => Vec::new(),
        MoveOutcome::Unreachable => vec![
            MenuCommand::StopMotion,
            MenuCommand::PlayOnce(anim.to_owned()),
        ],
    }
}

/// 条目是否有可用的睡觉动作套（三段均至少有一个非空名字）。
pub fn has_usable_sleep(animations: &Animations) -> bool {
    animations.sleep.as_deref().is_some_and(|sets| {
        sets.iter().any(|set| {
            set.start.iter().any(|name| !name.is_empty())
                && set.loop_names.iter().any(|name| !name.is_empty())
                && set.end.iter().any(|name| !name.is_empty())
        })
    })
}

/// 原生菜单的可变开关（避免一长串裸布尔参数）。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeMenuFlags {
    pub sleeping: bool,
    pub has_sleep: bool,
    pub ds_bot_bound: bool,
    pub dsh_main_available: bool,
    pub balance_enabled: bool,
}

/// 原生菜单默认项（未套白名单）。绑定 DS-Bot 时不提供「新建对话」：会话由 DS-Bot 管理。
fn native_menu_defaults(
    anims: &Animations,
    flags: NativeMenuFlags,
    meme_entry: Option<MenuNode>,
) -> Vec<MenuNode> {
    let NativeMenuFlags {
        sleeping,
        has_sleep,
        ds_bot_bound,
        dsh_main_available,
        balance_enabled,
    } = flags;
    let mut nodes = Vec::new();
    if dsh_main_available {
        nodes.push(MenuNode::Leaf(MenuLeaf::action(
            &i18n::t("pa.menu.open_main"),
            MenuAction::OpenMain,
        )));
    }
    nodes.push(MenuNode::Leaf(MenuLeaf::action(
        &i18n::t("pa.menu.prompt"),
        MenuAction::Prompt,
    )));
    nodes.push(MenuNode::Leaf(MenuLeaf::action(
        &i18n::t("pa.menu.settings"),
        MenuAction::Settings,
    )));
    nodes.push(MenuNode::Leaf(MenuLeaf::action(
        &i18n::t("pa.menu.big_bang"),
        MenuAction::BigBang,
    )));
    if !ds_bot_bound {
        nodes.push(MenuNode::Leaf(MenuLeaf::action(
            &i18n::t("pa.menu.new_chat"),
            MenuAction::NewChat,
        )));
    }
    nodes.push(MenuNode::Leaf(MenuLeaf::action(
        &i18n::t("pa.menu.reconnect"),
        MenuAction::Reconnect,
    )));
    if balance_enabled {
        nodes.push(MenuNode::Leaf(MenuLeaf::action(
            &i18n::t("pa.menu.show_balance"),
            MenuAction::ShowBalance,
        )));
    }
    nodes.extend(build_menu_tree(anims));
    if let Some(entry) = meme_entry {
        nodes.push(entry);
    }
    if has_sleep {
        let (label, action) = if sleeping {
            (i18n::t("pa.menu.wake"), MenuAction::Wake)
        } else {
            (i18n::t("pa.menu.sleep"), MenuAction::Sleep)
        };
        nodes.push(MenuNode::Leaf(MenuLeaf::action(&label, action)));
    }
    nodes.push(MenuNode::Leaf(MenuLeaf::action(
        &i18n::t("pa.menu.home"),
        MenuAction::Home,
    )));
    nodes.push(MenuNode::Leaf(MenuLeaf::action(
        &i18n::t("pa.menu.reload"),
        MenuAction::Reload,
    )));
    nodes.push(MenuNode::Leaf(MenuLeaf::action(
        &i18n::t("pa.menu.about"),
        MenuAction::About,
    )));
    nodes.push(MenuNode::Leaf(MenuLeaf::action(
        &i18n::t("pa.menu.quit"),
        MenuAction::Quit,
    )));
    nodes
}

/// 原生右键菜单：打开主窗口/快捷输入/立即重连/动作/睡觉/回到初始位置/重载配置/关于/退出。
///
/// 套条目级 `menu` 白名单；白名单非空但一个键都没命中时回退完整默认菜单并 warn 一次
/// （保留退出入口，见规格 D9 推荐方案；纯函数 [`apply_menu_config`] 仍按上游返回空）。
pub fn build_native_menu(
    anims: &Animations,
    menu: Option<&[String]>,
    flags: NativeMenuFlags,
) -> Vec<MenuNode> {
    build_native_menu_with(anims, menu, flags, None)
}

/// 与 [`build_native_menu`] 相同，额外挂上本地表情包「配图」分支（`None` = 不显示该项）。
pub fn build_native_menu_with(
    anims: &Animations,
    menu: Option<&[String]>,
    flags: NativeMenuFlags,
    meme_entry: Option<MenuNode>,
) -> Vec<MenuNode> {
    build_native_menu_with_more(anims, menu, flags, meme_entry, &[])
}

/// 与 [`build_native_menu`] 相同，并在末尾追加驱动协议注册的第三方「更多」分组
/// （`more` 为空时不出现该分组，白名单也只筛内置项）。
pub fn build_native_menu_with_more(
    anims: &Animations,
    menu: Option<&[String]>,
    flags: NativeMenuFlags,
    meme_entry: Option<MenuNode>,
    more: &[MenuMoreItem],
) -> Vec<MenuNode> {
    let defaults = native_menu_defaults(anims, flags, meme_entry);
    let mut tree = if menu.is_some_and(|items| !items.is_empty()) {
        let filtered = apply_menu_config(defaults.clone(), menu);
        if filtered.is_empty() {
            log::warn!("pet: menu whitelist matched no native item; falling back to the full menu");
            defaults
        } else {
            filtered
        }
    } else {
        defaults
    };
    if let Some(branch) = build_more_branch(more) {
        tree.push(branch);
    }
    tree
}

/// 原生菜单树的空标签检查/调试用辅助（测试与日志共用：一级节点标签）。
pub fn top_level_labels(tree: &[MenuNode]) -> Vec<String> {
    tree.iter()
        .map(MenuNode::subtree_label)
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pet::config::{Category, MoveSpec, MovesConfig, SleepSet};
    use serde_json::json;
    use std::collections::BTreeMap;

    fn animations() -> Animations {
        Animations {
            idle: vec!["idle1".to_owned(), "idle2".to_owned()],
            turn: vec!["turn1".to_owned()],
            drag: vec![],
            clicks: vec![],
            impacts: vec![],
            moves: MovesConfig {
                default: BTreeMap::new(),
                actions: vec![MoveSpec {
                    name: "walk1".to_owned(),
                    params: BTreeMap::new(),
                }],
            },
            categories: vec![Category {
                id: "text".to_owned(),
                weight: 1.0,
                no_mirror: true,
                actions: vec!["say1".to_owned()],
            }],
            events: BTreeMap::from([
                (
                    "balance".to_owned(),
                    vec![EventSlot::One("余额1".to_owned())],
                ),
                (
                    "whisper".to_owned(),
                    vec![EventSlot::Many(vec![
                        "碎碎念1".to_owned(),
                        "碎碎念2".to_owned(),
                    ])],
                ),
            ]),
            sleep: Some(vec![SleepSet {
                start: vec!["睡-开始".to_owned()],
                loop_names: vec!["睡-循环".to_owned()],
                end: vec!["睡-起来".to_owned()],
            }]),
            baifan: None,
        }
    }

    fn leaf(action: MenuAction) -> MenuNode {
        MenuNode::Leaf(MenuLeaf::action(action.key(), action))
    }

    fn sample_tree() -> Vec<MenuNode> {
        vec![
            leaf(MenuAction::ShowBalance),
            leaf(MenuAction::Whisper),
            leaf(MenuAction::Chat),
            MenuNode::Branch {
                id: Some(MenuBranchId::Anim),
                label: "动作".to_owned(),
                children: vec![],
            },
            MenuNode::Branch {
                id: None,
                label: "无 id 分支".to_owned(),
                children: vec![],
            },
        ]
    }

    fn labels(nodes: &[MenuNode]) -> Vec<&str> {
        nodes.iter().map(MenuNode::subtree_label).collect()
    }

    fn labels_owned(nodes: &[MenuNode]) -> Vec<String> {
        labels(nodes).into_iter().map(str::to_owned).collect()
    }

    #[test]
    fn apply_menu_config_filters_in_config_order_and_handles_edges() {
        assert_eq!(apply_menu_config(sample_tree(), None), sample_tree());
        assert_eq!(apply_menu_config(sample_tree(), Some(&[])), sample_tree());
        let out = apply_menu_config(
            sample_tree(),
            Some(&["chat".to_owned(), "show-balance".to_owned()]),
        );
        assert_eq!(labels(&out), ["chat", "show-balance"]);
        assert_eq!(
            labels(&apply_menu_config(
                sample_tree(),
                Some(&["whisper".to_owned()])
            )),
            ["whisper"]
        );
        assert_eq!(
            labels(&apply_menu_config(
                sample_tree(),
                Some(&["不存在的键".to_owned(), "chat".to_owned()])
            )),
            ["chat"]
        );
        assert_eq!(
            labels(&apply_menu_config(
                sample_tree(),
                Some(&[
                    "chat".to_owned(),
                    "show-balance".to_owned(),
                    "chat".to_owned()
                ])
            )),
            ["chat", "show-balance"]
        );
        assert!(apply_menu_config(sample_tree(), Some(&["nope".to_owned()])).is_empty());
        assert_eq!(
            labels(&apply_menu_config(
                sample_tree(),
                Some(&["anim".to_owned(), "无 id 分支".to_owned()])
            )),
            ["动作", "无 id 分支"]
        );
        assert_eq!(
            labels(&apply_menu_config(
                sample_tree(),
                Some(&[" chat ".to_owned(), "   ".to_owned()])
            )),
            ["chat"]
        );
    }

    #[test]
    fn menu_key_of_maps_leaves_branches_and_wake_alias() {
        assert_eq!(
            menu_key_of(&leaf(MenuAction::Chat)).as_deref(),
            Some("chat")
        );
        assert_eq!(
            menu_key_of(&leaf(MenuAction::Wake)).as_deref(),
            Some("sleep")
        );
        assert_eq!(
            menu_key_of(&leaf(MenuAction::Sleep)).as_deref(),
            Some("sleep")
        );
        assert_eq!(menu_key_of(&MenuNode::Leaf(MenuLeaf::anim("待机"))), None);
        assert_eq!(
            menu_key_of(&MenuNode::Branch {
                id: Some(MenuBranchId::Display),
                label: "显示位置".to_owned(),
                children: vec![],
            })
            .as_deref(),
            Some("display")
        );
        assert_eq!(
            menu_key_of(&MenuNode::Branch {
                id: None,
                label: "临时分支".to_owned(),
                children: vec![],
            })
            .as_deref(),
            Some("临时分支")
        );
    }

    #[test]
    fn sleep_allowlist_matches_upstream_and_native_maintenance() {
        for action in [
            MenuAction::Sleep,
            MenuAction::Wake,
            MenuAction::Home,
            MenuAction::SetDisplay,
            MenuAction::Reload,
            MenuAction::ThirdParty,
            MenuAction::OpenMain,
            MenuAction::Prompt,
            MenuAction::BigBang,
            MenuAction::Reconnect,
            MenuAction::About,
            MenuAction::Quit,
        ] {
            assert!(is_sleep_allowed_action(Some(&action)), "{action:?}");
        }
        for action in [
            MenuAction::Chat,
            MenuAction::Whisper,
            MenuAction::ShowBalance,
            MenuAction::ShowBalanceProvider,
            MenuAction::Todo,
        ] {
            assert!(!is_sleep_allowed_action(Some(&action)), "{action:?}");
        }
        assert!(!is_sleep_allowed_action(None));
    }

    #[test]
    fn display_menu_branch_has_four_items_and_hints() {
        let node = display_menu_branch();
        match node {
            MenuNode::Branch {
                id,
                label,
                children,
                ..
            } => {
                assert_eq!(id, Some(MenuBranchId::Display));
                assert_eq!(label, crate::i18n::t("pa.menu.display"));
                assert_eq!(
                    labels_owned(&children),
                    [
                        crate::i18n::t("pa.menu.display.web"),
                        crate::i18n::t("pa.menu.display.desktop"),
                        crate::i18n::t("pa.menu.display.both"),
                        crate::i18n::t("pa.menu.display.none"),
                    ]
                );
                let hints: Vec<String> = children
                    .iter()
                    .map(|child| match child {
                        MenuNode::Leaf(leaf) => leaf.hint.clone().unwrap_or_default(),
                        _ => panic!("leaf expected"),
                    })
                    .collect();
                assert_eq!(
                    hints,
                    [
                        crate::i18n::t_args("pa.menu.display.hint_key", &[("key", "1")]),
                        crate::i18n::t_args("pa.menu.display.hint_key", &[("key", "2")]),
                        crate::i18n::t_args("pa.menu.display.hint_key", &[("key", "3")]),
                        crate::i18n::t_args("pa.menu.display.hint_key", &[("key", "4")]),
                    ]
                );
                for child in children {
                    match child {
                        MenuNode::Leaf(leaf) => {
                            assert_eq!(leaf.action, Some(MenuAction::SetDisplay));
                            assert!(leaf.display.is_some());
                        }
                        _ => panic!("leaf expected"),
                    }
                }
            }
            _ => panic!("branch expected"),
        }
    }

    #[test]
    fn build_more_branch_and_read_menu_items() {
        assert_eq!(build_more_branch(&[]), None);
        let unique = build_more_branch(&[
            MenuMoreItem {
                owner: "状态桥".to_owned(),
                label: "今日积分".to_owned(),
            },
            MenuMoreItem {
                owner: "小游戏".to_owned(),
                label: "弹弓".to_owned(),
            },
        ])
        .unwrap();
        match unique {
            MenuNode::Branch {
                id,
                label,
                children,
            } => {
                assert_eq!(id, Some(MenuBranchId::More));
                assert_eq!(label, crate::i18n::t("pa.menu.more"));
                assert_eq!(labels(&children), ["今日积分", "弹弓"]);
                for child in children {
                    match child {
                        MenuNode::Leaf(leaf) => {
                            assert_eq!(leaf.action, Some(MenuAction::ThirdParty));
                            assert!(leaf.owner.is_some());
                        }
                        _ => panic!("leaf expected"),
                    }
                }
            }
            _ => panic!("branch expected"),
        }
        let duplicates = build_more_branch(&[
            MenuMoreItem {
                owner: "插件A".to_owned(),
                label: "签到".to_owned(),
            },
            MenuMoreItem {
                owner: "插件B".to_owned(),
                label: "签到".to_owned(),
            },
            MenuMoreItem {
                owner: "插件A".to_owned(),
                label: "查积分".to_owned(),
            },
            MenuMoreItem {
                owner: "插件B".to_owned(),
                label: "查积分".to_owned(),
            },
        ])
        .unwrap();
        match duplicates {
            MenuNode::Branch { children, .. } => {
                assert_eq!(labels(&children), ["插件A", "插件B"]);
                match &children[0] {
                    MenuNode::Branch { children, .. } => {
                        assert_eq!(labels(children), ["签到", "查积分"])
                    }
                    _ => panic!("owner branch expected"),
                }
            }
            _ => panic!("branch expected"),
        }
        let mixed = build_more_branch(&[
            MenuMoreItem {
                owner: "插件A".to_owned(),
                label: "签到".to_owned(),
            },
            MenuMoreItem {
                owner: "小游戏".to_owned(),
                label: "弹弓".to_owned(),
            },
            MenuMoreItem {
                owner: "插件B".to_owned(),
                label: "签到".to_owned(),
            },
        ])
        .unwrap();
        match mixed {
            MenuNode::Branch { children, .. } => {
                assert_eq!(labels(&children), ["插件A", "弹弓", "插件B"]);
            }
            _ => panic!("branch expected"),
        }

        let data = json!({
            "items": [
                {"owner": "插件A", "label": "签到", "target": "web"},
                {"owner": "插件B", "label": "签到", "target": "desktop"},
                {"owner": "", "label": "空 owner"},
                {"owner": "插件C", "label": ""},
                {"owner": "插件D", "label": "坏 target", "target": 42},
                "bad",
            ],
        });
        let desktop = read_menu_items(&data, Surface::Desktop);
        assert_eq!(
            desktop,
            vec![
                MenuMoreItem {
                    owner: "插件B".to_owned(),
                    label: "签到".to_owned()
                },
                MenuMoreItem {
                    owner: "插件D".to_owned(),
                    label: "坏 target".to_owned()
                }
            ]
        );
        let web = read_menu_items(&data, Surface::Web);
        assert_eq!(web[0].owner, "插件A");
        assert!(web.iter().any(|item| item.owner == "插件D"));
        let filtered = build_more_branch(&desktop).unwrap();
        match filtered {
            MenuNode::Branch { children, .. } => {
                assert_eq!(labels(&children), ["签到", "坏 target"]);
            }
            _ => panic!("branch expected"),
        }
        assert!(read_menu_items(&json!(null), Surface::Web).is_empty());
        assert!(read_menu_items(&json!({"items": "nope"}), Surface::Web).is_empty());
    }

    #[test]
    fn build_menu_tree_groups_pools_categories_and_events() {
        assert!(build_menu_tree(&Animations::default()).is_empty());
        let tree = build_menu_tree(&animations());
        assert_eq!(tree.len(), 1);
        match &tree[0] {
            MenuNode::Branch {
                id,
                label,
                children,
            } => {
                assert_eq!(*id, Some(MenuBranchId::Anim));
                assert_eq!(label, &crate::i18n::t("pa.menu.anim"));
                assert_eq!(
                    labels_owned(children),
                    [
                        crate::i18n::t("pa.menu.pool.idle"),
                        crate::i18n::t("pa.menu.pool.turn"),
                        crate::i18n::t("pa.menu.pool.moves"),
                        "text".to_owned(),
                        crate::i18n::t("pa.menu.event.balance"),
                        crate::i18n::t("pa.menu.event.whisper"),
                    ]
                );
                match &children[5] {
                    MenuNode::Branch { children, .. } => {
                        assert_eq!(labels(children), ["碎碎念1", "碎碎念2"]);
                    }
                    _ => panic!("event group expected"),
                }
            }
            _ => panic!("branch expected"),
        }
        assert!(is_no_mirror_animation(&animations().categories, "say1"));
        assert!(!is_no_mirror_animation(&animations().categories, "idle1"));
    }

    #[test]
    fn event_label_localizes_known_keys_and_keeps_unknown_keys() {
        assert_eq!(
            event_label("balance"),
            crate::i18n::t("pa.menu.event.balance")
        );
        assert_eq!(
            event_label("whisper"),
            crate::i18n::t("pa.menu.event.whisper")
        );
        assert_eq!(
            event_label("workStatus"),
            crate::i18n::t("pa.menu.event.work_status")
        );
        assert_eq!(event_label("other"), "other");
    }

    #[test]
    fn memes_grouping_and_branch_match_the_source() {
        let three = || {
            vec![
                ("甲".to_owned(), "第一张".to_owned()),
                ("乙".to_owned(), "第二张".to_owned()),
                ("丙".to_owned(), "第三张".to_owned()),
            ]
        };
        let off = group_memes(&MemeGroupSource {
            memes: three(),
            chat_image_enabled: Some(false),
            chat_image_limit: Some(2.0),
        });
        assert!(off.chat.is_empty());
        assert_eq!(off.other, ["甲", "乙", "丙"]);
        let default_off = group_memes(&MemeGroupSource {
            memes: three(),
            ..Default::default()
        });
        assert!(default_off.chat.is_empty());
        let limited = group_memes(&MemeGroupSource {
            memes: three(),
            chat_image_enabled: Some(true),
            chat_image_limit: Some(2.0),
        });
        assert_eq!(limited.chat, ["甲", "乙"]);
        assert_eq!(limited.other, ["丙"]);
        for limit in [Some(0.0), None, Some(99.0)] {
            let groups = group_memes(&MemeGroupSource {
                memes: three(),
                chat_image_enabled: Some(true),
                chat_image_limit: limit,
            });
            assert_eq!(groups.chat, ["甲", "乙", "丙"]);
            assert!(groups.other.is_empty());
        }
        let filtered = group_memes(&MemeGroupSource {
            memes: vec![
                ("甲".to_owned(), "有描述".to_owned()),
                ("乙".to_owned(), "".to_owned()),
                ("丙".to_owned(), "   ".to_owned()),
                ("丁".to_owned(), "有描述".to_owned()),
            ],
            chat_image_enabled: Some(true),
            chat_image_limit: Some(10.0),
        });
        assert_eq!(filtered.chat, ["甲", "丁"]);

        assert!(build_meme_branch(&MemeGroupSource::default(), None).is_none());
        let branch = build_meme_branch(
            &MemeGroupSource {
                memes: three(),
                chat_image_enabled: Some(true),
                chat_image_limit: Some(2.0),
            },
            Some(&|name| meme_thumb_url("/x", Some("main"), name)),
        )
        .unwrap();
        match branch {
            MenuNode::Branch {
                id,
                label,
                children,
            } => {
                assert_eq!(id, Some(MenuBranchId::Meme));
                assert_eq!(label, crate::i18n::t("pa.menu.meme"));
                assert_eq!(
                    labels_owned(&children),
                    [
                        crate::i18n::t("pa.menu.meme.chat"),
                        crate::i18n::t("pa.menu.meme.other"),
                    ]
                );
                match &children[0] {
                    MenuNode::Branch { children, .. } => {
                        assert_eq!(labels(children), ["甲", "乙"]);
                        if let MenuNode::Leaf(leaf) = &children[0] {
                            assert_eq!(leaf.action, Some(MenuAction::Whisper));
                            assert_eq!(leaf.image.as_deref(), Some("甲"));
                            assert_eq!(
                                leaf.thumb.as_deref(),
                                Some("/x/pic/memes/main/%E7%94%B2.png")
                            );
                        }
                    }
                    _ => panic!("group expected"),
                }
            }
            _ => panic!("branch expected"),
        }
        let only_other = build_meme_branch(
            &MemeGroupSource {
                memes: three(),
                chat_image_enabled: Some(false),
                chat_image_limit: None,
            },
            None,
        )
        .unwrap();
        match only_other {
            MenuNode::Branch { children, .. } => {
                assert_eq!(
                    labels_owned(&children),
                    [crate::i18n::t("pa.menu.meme.other")]
                );
            }
            _ => panic!("branch expected"),
        }
        assert_eq!(
            meme_thumb_url("/base/", Some("  "), "大 的"),
            "/base//pic/memes/main/%E5%A4%A7%20%E7%9A%84.png"
        );
    }

    #[test]
    fn native_meme_picker_entry_sits_between_anim_and_sleep() {
        let anims = animations();
        assert!(meme_menu_leaf(false).is_none());
        let leaf_node = meme_menu_leaf(true).expect("meme leaf");
        let MenuNode::Leaf(leaf) = &leaf_node else {
            panic!("leaf expected");
        };
        assert_eq!(leaf.action, Some(MenuAction::Meme));
        assert_eq!(leaf.label, crate::i18n::t("pa.menu.meme"));
        assert_eq!(menu_key_of(&leaf_node).as_deref(), Some("meme"));
        assert_eq!(
            dispatch_menu_action(leaf, false, Facing::Left, &anims, false, false),
            vec![MenuCommand::OpenMemePicker]
        );
        // 睡着时被睡眠闸门拦下。
        assert!(dispatch_menu_action(leaf, false, Facing::Left, &anims, true, false).is_empty());

        // 没有图片的 whisper 叶子不发命令；带图片的点播走 ShowMeme。
        let bare = MenuLeaf::action("说话", MenuAction::Whisper);
        assert!(dispatch_menu_action(&bare, false, Facing::Left, &anims, false, false).is_empty());
        let mut image_leaf = MenuLeaf::action("可爱", MenuAction::Whisper);
        image_leaf.image = Some("可爱".to_owned());
        assert_eq!(
            dispatch_menu_action(&image_leaf, false, Facing::Left, &anims, false, false),
            vec![MenuCommand::ShowMeme("可爱".to_owned())]
        );

        // 挂进原生菜单：出现在动作树之后、睡觉之前，并受 menu 白名单裁剪。
        let flags = NativeMenuFlags {
            sleeping: false,
            has_sleep: true,
            ds_bot_bound: false,
            dsh_main_available: false,
            balance_enabled: false,
        };
        let tree = build_native_menu_with(&anims, None, flags, Some(leaf_node.clone()));
        let labels = top_level_labels(&tree);
        let position = labels
            .iter()
            .position(|label| label == &crate::i18n::t("pa.menu.meme"))
            .expect("meme entry in native menu");
        assert_eq!(labels[position - 1], crate::i18n::t("pa.menu.anim"));
        assert_eq!(labels[position + 1], crate::i18n::t("pa.menu.sleep"));
        let filtered = build_native_menu_with(
            &anims,
            Some(&["meme".to_owned(), "home".to_owned()]),
            flags,
            Some(leaf_node),
        );
        assert_eq!(
            labels_owned(&filtered),
            [
                crate::i18n::t("pa.menu.meme"),
                crate::i18n::t("pa.menu.home")
            ]
        );
    }

    #[test]
    fn dispatch_menu_action_gates_sleep_and_maps_cheer_commands() {
        let anims = animations();
        let chat = MenuLeaf::action("对话", MenuAction::Chat);
        assert_eq!(
            dispatch_menu_action(&chat, false, Facing::Left, &anims, true, false),
            Vec::<MenuCommand>::new()
        );
        assert!(sleep_blocked(&chat, true, false));
        assert!(!sleep_blocked(&chat, true, true));
        // 维护类与睡觉/起来照常放行。
        let home = MenuLeaf::action("回到初始位置", MenuAction::Home);
        assert_eq!(
            dispatch_menu_action(&home, false, Facing::Left, &anims, true, false),
            vec![MenuCommand::Home]
        );
        let sleep = MenuLeaf::action("睡觉", MenuAction::Sleep);
        assert_eq!(
            dispatch_menu_action(&sleep, false, Facing::Left, &anims, false, false),
            vec![MenuCommand::Sleep]
        );
        let wake = MenuLeaf::action("起来", MenuAction::Wake);
        assert_eq!(
            dispatch_menu_action(&wake, false, Facing::Left, &anims, true, false),
            vec![MenuCommand::Wake]
        );
        for (action, expected) in [
            (MenuAction::OpenMain, MenuCommand::OpenMain),
            (MenuAction::Prompt, MenuCommand::Prompt),
            (MenuAction::BigBang, MenuCommand::BigBang),
            (MenuAction::Reconnect, MenuCommand::Reconnect),
            (MenuAction::About, MenuCommand::About),
            (MenuAction::Quit, MenuCommand::Quit),
            (MenuAction::Reload, MenuCommand::Reload),
        ] {
            let node = MenuLeaf::action(action.key(), action);
            assert_eq!(
                dispatch_menu_action(&node, false, Facing::Left, &anims, true, false),
                vec![expected]
            );
        }
        // 动画叶子：睡眠被拒（action 为 None）。
        let idle = MenuLeaf::anim("idle1");
        assert!(dispatch_menu_action(&idle, false, Facing::Left, &anims, true, false).is_empty());
        assert_eq!(
            dispatch_menu_action(&idle, false, Facing::Left, &anims, false, false),
            vec![
                MenuCommand::StopMotion,
                MenuCommand::PlayOnce("idle1".to_owned())
            ]
        );
        // 文字类朝右强制朝左；keepFacing 例外。
        let say = MenuLeaf::anim("say1");
        assert_eq!(
            dispatch_menu_action(&say, false, Facing::Right, &anims, false, false),
            vec![
                MenuCommand::FaceLeft,
                MenuCommand::StopMotion,
                MenuCommand::PlayOnce("say1".to_owned())
            ]
        );
        assert_eq!(
            dispatch_menu_action(&say, true, Facing::Right, &anims, false, false),
            vec![
                MenuCommand::StopMotion,
                MenuCommand::PlayOnce("say1".to_owned())
            ]
        );
        assert_eq!(
            dispatch_menu_action(&say, false, Facing::Left, &anims, false, false),
            vec![
                MenuCommand::StopMotion,
                MenuCommand::PlayOnce("say1".to_owned())
            ]
        );
        // 移动类：成功/占用不换源，挪不动退化为纯播放。
        let walk = MenuLeaf::anim("walk1");
        assert_eq!(
            dispatch_menu_action(&walk, false, Facing::Left, &anims, false, false),
            vec![MenuCommand::TryMove("walk1".to_owned())]
        );
        assert_eq!(
            resolve_move_outcome(&MoveOutcome::Busy, "walk1"),
            Vec::<MenuCommand>::new()
        );
        assert_eq!(
            resolve_move_outcome(&MoveOutcome::Ok("walk1".to_owned()), "walk1"),
            Vec::<MenuCommand>::new()
        );
        assert_eq!(
            resolve_move_outcome(&MoveOutcome::Unreachable, "walk1"),
            vec![
                MenuCommand::StopMotion,
                MenuCommand::PlayOnce("walk1".to_owned())
            ]
        );
    }

    #[test]
    fn native_menu_orders_items_and_respects_the_whitelist() {
        let anims = animations();
        assert!(has_usable_sleep(&anims));
        let tree = build_native_menu(
            &anims,
            None,
            NativeMenuFlags {
                sleeping: false,
                has_sleep: true,
                ds_bot_bound: false,
                dsh_main_available: true,
                balance_enabled: true,
            },
        );
        assert_eq!(
            top_level_labels(&tree),
            [
                crate::i18n::t("pa.menu.open_main"),
                crate::i18n::t("pa.menu.prompt"),
                crate::i18n::t("pa.menu.settings"),
                crate::i18n::t("pa.menu.big_bang"),
                crate::i18n::t("pa.menu.new_chat"),
                crate::i18n::t("pa.menu.reconnect"),
                crate::i18n::t("pa.menu.show_balance"),
                crate::i18n::t("pa.menu.anim"),
                crate::i18n::t("pa.menu.sleep"),
                crate::i18n::t("pa.menu.home"),
                crate::i18n::t("pa.menu.reload"),
                crate::i18n::t("pa.menu.about"),
                crate::i18n::t("pa.menu.quit"),
            ]
        );
        let sleeping_tree = build_native_menu(
            &anims,
            None,
            NativeMenuFlags {
                sleeping: true,
                has_sleep: true,
                ds_bot_bound: false,
                dsh_main_available: true,
                balance_enabled: true,
            },
        );
        assert_eq!(
            top_level_labels(&sleeping_tree),
            [
                crate::i18n::t("pa.menu.open_main"),
                crate::i18n::t("pa.menu.prompt"),
                crate::i18n::t("pa.menu.settings"),
                crate::i18n::t("pa.menu.big_bang"),
                crate::i18n::t("pa.menu.new_chat"),
                crate::i18n::t("pa.menu.reconnect"),
                crate::i18n::t("pa.menu.show_balance"),
                crate::i18n::t("pa.menu.anim"),
                crate::i18n::t("pa.menu.wake"),
                crate::i18n::t("pa.menu.home"),
                crate::i18n::t("pa.menu.reload"),
                crate::i18n::t("pa.menu.about"),
                crate::i18n::t("pa.menu.quit"),
            ]
        );
        // 没有可用 sleep 套不出现睡觉项。
        let mut no_sleep = anims.clone();
        no_sleep.sleep = Some(vec![SleepSet {
            start: vec![],
            loop_names: vec!["l".to_owned()],
            end: vec!["e".to_owned()],
        }]);
        assert!(!has_usable_sleep(&no_sleep));
        let no_sleep_tree = build_native_menu(
            &no_sleep,
            None,
            NativeMenuFlags {
                sleeping: false,
                has_sleep: false,
                ds_bot_bound: false,
                dsh_main_available: true,
                balance_enabled: true,
            },
        );
        assert!(!top_level_labels(&no_sleep_tree).contains(&crate::i18n::t("pa.menu.sleep")));

        // 白名单按配置顺序裁剪；sleep 键同时选睡眠/起来。
        let filtered = build_native_menu(
            &anims,
            Some(&["anim".to_owned(), "sleep".to_owned(), "home".to_owned()]),
            NativeMenuFlags {
                sleeping: false,
                has_sleep: true,
                ds_bot_bound: false,
                dsh_main_available: true,
                balance_enabled: true,
            },
        );
        assert_eq!(
            labels_owned(&filtered),
            [
                crate::i18n::t("pa.menu.anim"),
                crate::i18n::t("pa.menu.sleep"),
                crate::i18n::t("pa.menu.home"),
            ]
        );
        // 全部未命中：回退完整默认菜单（保留退出入口）。
        let fallback = build_native_menu(
            &anims,
            Some(&["chat".to_owned(), "nope".to_owned()]),
            NativeMenuFlags {
                sleeping: false,
                has_sleep: true,
                ds_bot_bound: false,
                dsh_main_available: true,
                balance_enabled: true,
            },
        );
        assert_eq!(fallback, tree);

        // 绑定 DS-Bot 时会话交给它管理，菜单里不再出现「新建对话」。
        // DSH 主窗口入口仅在 dsh_main_available 时出现；设置中心始终可达。
        let no_dsh = build_native_menu(
            &anims,
            None,
            NativeMenuFlags {
                sleeping: false,
                has_sleep: true,
                ds_bot_bound: false,
                dsh_main_available: false,
                balance_enabled: true,
            },
        );
        let no_dsh_labels = top_level_labels(&no_dsh);
        assert!(!no_dsh_labels.contains(&crate::i18n::t("pa.menu.open_main")));
        assert!(no_dsh_labels.contains(&crate::i18n::t("pa.menu.settings")));
        let settings_leaf = MenuLeaf::action("设置中心", MenuAction::Settings);
        assert_eq!(
            dispatch_menu_action(&settings_leaf, false, Facing::Right, &anims, true, false),
            vec![MenuCommand::OpenSettings]
        );
        let bound = build_native_menu(
            &anims,
            None,
            NativeMenuFlags {
                sleeping: false,
                has_sleep: true,
                ds_bot_bound: true,
                dsh_main_available: true,
                balance_enabled: true,
            },
        );
        let bound_labels = top_level_labels(&bound);
        assert!(!bound_labels.contains(&crate::i18n::t("pa.menu.new_chat")));
        assert_eq!(
            bound_labels,
            [
                crate::i18n::t("pa.menu.open_main"),
                crate::i18n::t("pa.menu.prompt"),
                crate::i18n::t("pa.menu.settings"),
                crate::i18n::t("pa.menu.big_bang"),
                crate::i18n::t("pa.menu.reconnect"),
                crate::i18n::t("pa.menu.show_balance"),
                crate::i18n::t("pa.menu.anim"),
                crate::i18n::t("pa.menu.sleep"),
                crate::i18n::t("pa.menu.home"),
                crate::i18n::t("pa.menu.reload"),
                crate::i18n::t("pa.menu.about"),
                crate::i18n::t("pa.menu.quit"),
            ]
        );
    }

    #[test]
    fn show_balance_menu_item_is_hidden_when_disabled_and_gated_while_sleeping() {
        let anims = animations();
        let hidden = build_native_menu(
            &anims,
            None,
            NativeMenuFlags {
                sleeping: false,
                has_sleep: true,
                ds_bot_bound: false,
                dsh_main_available: true,
                balance_enabled: false,
            },
        );
        assert!(!top_level_labels(&hidden).contains(&crate::i18n::t("pa.menu.show_balance")));
        let leaf = MenuLeaf::action("查询余额", MenuAction::ShowBalance);
        assert_eq!(
            dispatch_menu_action(&leaf, false, Facing::Left, &anims, false, false),
            vec![MenuCommand::ShowBalance]
        );
        assert!(sleep_blocked(&leaf, true, false));
        assert!(dispatch_menu_action(&leaf, false, Facing::Left, &anims, true, false).is_empty());
    }

    #[test]
    fn about_text_carries_attribution_url_license_and_no_redistribution() {
        let text = about_text();
        for needle in [
            "dsh-pet",
            "https://github.com/PC2005-cloud/dsh-pet",
            "MIT",
            "CC BY-NC-SA 4.0",
        ] {
            assert!(text.contains(needle), "missing {needle:?}");
        }
        assert!(text.contains(DSH_PET_VERSION));
        let expected_zh = crate::i18n::t_args_in(
            crate::i18n::Locale::ZhCn,
            "pa.about.attribution",
            &[
                ("version", DSH_PET_VERSION),
                ("url", "https://github.com/PC2005-cloud/dsh-pet"),
            ],
        );
        assert_eq!(text, expected_zh);
        let english = crate::i18n::t_args_in(
            crate::i18n::Locale::En,
            "pa.about.attribution",
            &[
                ("version", DSH_PET_VERSION),
                ("url", "https://github.com/PC2005-cloud/dsh-pet"),
            ],
        );
        for needle in [
            "dsh-pet",
            "https://github.com/PC2005-cloud/dsh-pet",
            "MIT",
            "CC BY-NC-SA 4.0",
            "not distributed",
        ] {
            assert!(
                english.contains(needle),
                "missing {needle:?} in {english:?}"
            );
        }
    }
}
