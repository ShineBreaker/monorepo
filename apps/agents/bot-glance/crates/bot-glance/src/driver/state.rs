//! 驱动服务的协议侧状态：连接表、占用锁与第三方菜单注册。
//!
//! 这里只有纯数据结构与规则，不碰 socket、不碰 GTK；服务端在每条请求前后调用它，
//! GTK 侧的当前状态经 [`crate::driver::host::DriverFacts`] 传入 [`DriverState::snapshot`] 合并。

use crate::driver::host::DriverFacts;
use crate::driver::protocol::{
    ErrorCode, MenuItem, ProtocolError, DEFAULT_LOCK_TTL_MS, MAX_CLIENTS, MAX_MENU_OWNERS,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// 一个已连接的客户端。
#[derive(Clone, Debug)]
pub struct ClientEntry {
    pub id: u64,
    pub label: Option<String>,
    /// 事件广播通道；纯状态单测里为 `None`。
    pub events: Option<async_channel::Sender<Value>>,
}

/// 占用锁的持有者信息。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockHeld {
    pub client: u64,
    pub label: Option<String>,
    pub acquired_at: Instant,
    pub ttl: Duration,
}

impl LockHeld {
    /// 面向协议与日志的持有者名：显式标签优先，退回连接号。
    pub fn owner(&self) -> String {
        self.label
            .clone()
            .unwrap_or_else(|| format!("client-{}", self.client))
    }

    pub fn expires_at(&self) -> Instant {
        self.acquired_at + self.ttl
    }

    pub fn remaining_ms(&self, now: Instant) -> u64 {
        self.expires_at()
            .saturating_duration_since(now)
            .as_millis()
            .min(u128::from(u64::MAX)) as u64
    }

    pub fn expired(&self, now: Instant) -> bool {
        now >= self.expires_at()
    }
}

/// 占用锁被撤销的原因。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RevokeCause {
    /// 用户直接操作（拖拽、点菜单）接管桌宠。
    User,
    /// 持有连接的客户端断开。
    Disconnect,
    /// 锁的 TTL 到期。
    Expired,
}

impl RevokeCause {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Disconnect => "disconnect",
            Self::Expired => "expired",
        }
    }
}

/// 一次锁撤销的结果；服务端据此广播 `lock_revoked`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revoked {
    pub client: u64,
    pub owner: String,
    pub label: Option<String>,
    pub cause: RevokeCause,
}

/// 一个 owner 注册的第三方菜单。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuRegistration {
    pub owner: String,
    pub client: u64,
    pub items: Vec<MenuItem>,
}

/// 外部写入的工作态快照（协议侧记录，供 `state` 与快照查询使用）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkSnapshot {
    pub state: Option<String>,
    pub task: Option<String>,
    pub title: Option<String>,
    pub backend: String,
    pub bot_id: String,
    pub conversation_id: Option<String>,
}

/// 驱动服务协议侧的全部可变状态。
#[derive(Debug, Default)]
pub struct DriverState {
    next_client_id: u64,
    clients: BTreeMap<u64, ClientEntry>,
    lock: Option<LockHeld>,
    menus: Vec<MenuRegistration>,
    work: Option<WorkSnapshot>,
}

impl DriverState {
    /// 登记一个新连接；已满 [`MAX_CLIENTS`] 时拒绝。
    pub fn connect(
        &mut self,
        events: Option<async_channel::Sender<Value>>,
        label: Option<String>,
    ) -> Result<u64, ProtocolError> {
        if self.clients.len() >= MAX_CLIENTS {
            return Err(ProtocolError::new(
                ErrorCode::TooManyClients,
                format!("already {MAX_CLIENTS} clients connected"),
            ));
        }
        self.next_client_id += 1;
        let id = self.next_client_id;
        self.clients.insert(id, ClientEntry { id, label, events });
        Ok(id)
    }

    /// 注销连接：持有中的占用锁立即撤销（原因 `disconnect`），注册的菜单一并清掉。
    pub fn disconnect(&mut self, client: u64) -> Option<Revoked> {
        self.clients.remove(&client);
        self.menus.retain(|menu| menu.client != client);
        if self.lock.as_ref().is_some_and(|held| held.client == client) {
            return self.take_lock(RevokeCause::Disconnect);
        }
        None
    }

    pub fn client_ids(&self) -> Vec<u64> {
        self.clients.keys().copied().collect()
    }

    pub fn client_count(&self) -> usize {
        self.clients.len()
    }

    /// 给某个连接推送一条事件帧；通道满或已关闭时返回 `false`。
    pub fn send_event(&self, client: u64, frame: &Value) -> bool {
        self.clients
            .get(&client)
            .and_then(|entry| entry.events.as_ref())
            .is_some_and(|events| events.try_send(frame.clone()).is_ok())
    }

    /// 广播事件给所有连接，返回实际投递成功的连接数。
    pub fn broadcast(&self, frame: &Value) -> usize {
        self.clients
            .values()
            .filter_map(|entry| entry.events.as_ref())
            .filter(|events| events.try_send(frame.clone()).is_ok())
            .count()
    }

    pub fn lock(&self) -> Option<&LockHeld> {
        self.lock.as_ref()
    }

    /// 锁是否挡住了这个连接（被别的连接持有且尚未过期）。
    pub fn lock_blocks(&self, client: u64, now: Instant) -> bool {
        self.lock
            .as_ref()
            .is_some_and(|held| held.client != client && !held.expired(now))
    }

    /// 取得（或续期）占用锁。
    pub fn acquire_lock(
        &mut self,
        client: u64,
        label: Option<String>,
        ttl_ms: Option<u64>,
        now: Instant,
    ) -> Result<LockHeld, ProtocolError> {
        if let Some(held) = &self.lock {
            if held.client != client && !held.expired(now) {
                return Err(ProtocolError::new(
                    ErrorCode::Locked,
                    format!("lock is held by {}", held.owner()),
                ));
            }
        }
        let ttl = Duration::from_millis(ttl_ms.unwrap_or(DEFAULT_LOCK_TTL_MS));
        let held = LockHeld {
            client,
            label,
            acquired_at: now,
            ttl,
        };
        self.lock = Some(held.clone());
        Ok(held)
    }

    /// 主动释放；没有持有时返回 `Ok(None)`，被别人持有时报 [`ErrorCode::Locked`]。
    pub fn release_lock(
        &mut self,
        client: u64,
        now: Instant,
    ) -> Result<Option<LockHeld>, ProtocolError> {
        let Some(held) = &self.lock else {
            return Ok(None);
        };
        if held.client != client {
            if held.expired(now) {
                self.lock = None;
                return Ok(None);
            }
            return Err(ProtocolError::new(
                ErrorCode::Locked,
                format!("lock is held by {}", held.owner()),
            ));
        }
        Ok(self.lock.take())
    }

    /// 用户接管：无论谁持有都撤销。
    pub fn revoke_by_user(&mut self) -> Option<Revoked> {
        self.take_lock(RevokeCause::User)
    }

    /// TTL 过期清理；未过期时返回 `None`。
    pub fn expire_lock(&mut self, now: Instant) -> Option<Revoked> {
        if self.lock.as_ref().is_some_and(|held| held.expired(now)) {
            return self.take_lock(RevokeCause::Expired);
        }
        None
    }

    fn take_lock(&mut self, cause: RevokeCause) -> Option<Revoked> {
        let held = self.lock.take()?;
        Some(Revoked {
            client: held.client,
            owner: held.owner(),
            label: held.label,
            cause,
        })
    }

    /// 注册（或替换）某个 owner 的第三方菜单；`items` 为空表示注销。
    pub fn register_menu(
        &mut self,
        client: u64,
        owner: &str,
        items: Vec<MenuItem>,
    ) -> Result<usize, ProtocolError> {
        let existing = self.menus.iter().position(|menu| menu.owner == owner);
        if items.is_empty() {
            if let Some(index) = existing {
                self.menus.remove(index);
            }
            return Ok(0);
        }
        for (index, item) in items.iter().enumerate() {
            if items[..index].iter().any(|other| other.label == item.label) {
                return Err(ProtocolError::new(
                    ErrorCode::InvalidField,
                    format!("duplicate menu label {:?} for owner {owner}", item.label),
                ));
            }
        }
        if existing.is_none() && self.menus.len() >= MAX_MENU_OWNERS {
            return Err(ProtocolError::new(
                ErrorCode::InvalidField,
                format!("at most {MAX_MENU_OWNERS} menu owners can be registered"),
            ));
        }
        let count = items.len();
        let registration = MenuRegistration {
            owner: owner.to_owned(),
            client,
            items,
        };
        match existing {
            Some(index) => self.menus[index] = registration,
            None => self.menus.push(registration),
        }
        Ok(count)
    }

    /// 当前注册的第三方菜单项（owner, label），供原生右键菜单拼「更多」分组。
    pub fn menu_entries(&self) -> Vec<(String, String)> {
        self.menus
            .iter()
            .flat_map(|menu| {
                menu.items
                    .iter()
                    .map(|item| (menu.owner.clone(), item.label.clone()))
            })
            .collect()
    }

    /// 找到被点击的第三方菜单项：按 owner + label 定位注册它的连接与条目。
    pub fn clicked_menu_item(&self, owner: &str, label: &str) -> Option<(u64, MenuItem)> {
        let menu = self.menus.iter().find(|menu| menu.owner == owner)?;
        let item = menu.items.iter().find(|item| item.label == label)?;
        Some((menu.client, item.clone()))
    }

    pub fn set_work(&mut self, work: Option<WorkSnapshot>) {
        self.work = work;
    }

    pub fn work(&self) -> Option<&WorkSnapshot> {
        self.work.as_ref()
    }

    /// 组装 `state` 快照：协议侧状态 + GTK 侧事实。
    ///
    /// 快照只回桌宠自己的可见状态（睡眠、位置、动画、气泡、工作档位）与协议侧的锁/菜单元数据，
    /// 不带任何后端会话正文、待办或笔记之类的私人内容。
    pub fn snapshot(&self, facts: &DriverFacts, now: Instant) -> Value {
        let pets = facts
            .pets
            .iter()
            .map(|pet| {
                json!({
                    "id": pet.id,
                    "sleeping": pet.sleeping,
                    "position": { "x": pet.position.0, "y": pet.position.1 },
                    "animation": pet.animation,
                    "bubble": { "text": pet.bubble_text, "image": pet.bubble_image },
                    "work_bubble": pet.work_bubble,
                })
            })
            .collect::<Vec<_>>();
        let lock = self.lock.as_ref().map(|held| {
            json!({
                "owner": held.owner(),
                "label": held.label,
                "remaining_ms": held.remaining_ms(now),
                "ttl_ms": held.ttl.as_millis().min(u128::from(u64::MAX)) as u64,
            })
        });
        let menu = self
            .menus
            .iter()
            .map(|registration| {
                json!({
                    "owner": registration.owner,
                    "items": registration
                        .items
                        .iter()
                        .map(|item| json!({
                            "id": item.id,
                            "label": item.label,
                            "action": item.action,
                        }))
                        .collect::<Vec<_>>(),
                })
            })
            .collect::<Vec<_>>();
        // `work` 恒为对象：前六项是驱动写入的协议记录，`active_state` 是桌宠此刻真实的工作档位。
        let work = match self.work.as_ref() {
            Some(work) => json!({
                "state": work.state,
                "task": work.task,
                "title": work.title,
                "backend": work.backend,
                "bot_id": work.bot_id,
                "conversation_id": work.conversation_id,
                "active_state": facts.work_state,
            }),
            None => json!({
                "state": null,
                "task": null,
                "title": null,
                "backend": null,
                "bot_id": null,
                "conversation_id": null,
                "active_state": facts.work_state,
            }),
        };
        json!({
            "companion": facts.companion,
            "pets": pets,
            "work": work,
            "lock": lock,
            "menu": menu,
            "clients": self.clients.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::host::{DriverFacts, PetFacts};
    use crate::driver::protocol::MAX_CLIENTS;

    fn item(id: &str, label: &str) -> MenuItem {
        MenuItem {
            id: id.to_owned(),
            label: label.to_owned(),
            action: None,
        }
    }

    #[test]
    fn connection_lifecycle_registers_and_releases_clients() {
        let mut state = DriverState::default();
        let first = state
            .connect(None, Some("alma".to_owned()))
            .expect("connect");
        let second = state.connect(None, None).expect("connect");
        assert_ne!(first, second);
        assert_eq!(state.client_count(), 2);
        assert_eq!(state.client_ids(), vec![first, second]);

        let now = Instant::now();
        state
            .acquire_lock(first, Some("alma".to_owned()), None, now)
            .expect("lock");
        let revoked = state.disconnect(first).expect("lock revoked on disconnect");
        assert_eq!(revoked.cause, RevokeCause::Disconnect);
        assert_eq!(revoked.owner, "alma");
        assert!(state.lock().is_none());
        assert_eq!(state.client_count(), 1);
    }

    #[test]
    fn connection_capacity_is_bounded() {
        let mut state = DriverState::default();
        for _ in 0..MAX_CLIENTS {
            state.connect(None, None).expect("connect within capacity");
        }
        let error = state.connect(None, None).expect_err("capacity reached");
        assert_eq!(error.code, ErrorCode::TooManyClients);
    }

    #[test]
    fn lock_blocks_other_clients_and_supports_renewal_and_release() {
        let mut state = DriverState::default();
        let first = state.connect(None, None).expect("connect");
        let second = state.connect(None, None).expect("connect");
        let now = Instant::now();

        state
            .acquire_lock(first, Some("alma".to_owned()), Some(5_000), now)
            .expect("lock");
        assert!(state.lock_blocks(second, now));
        assert!(!state.lock_blocks(first, now));
        let error = state
            .acquire_lock(second, None, None, now)
            .expect_err("second lock is refused");
        assert_eq!(error.code, ErrorCode::Locked);

        // 同一持有者续期与重复取得都成功。
        state
            .acquire_lock(first, Some("alma".to_owned()), Some(7_000), now)
            .expect("renew");
        assert_eq!(
            state.lock().expect("held").ttl,
            Duration::from_millis(7_000)
        );

        // 别人释放被拒绝，持有者释放成功。
        assert_eq!(
            state.release_lock(second, now).expect_err("not owner").code,
            ErrorCode::Locked
        );
        assert!(state.release_lock(first, now).expect("release").is_some());
        assert!(state
            .release_lock(first, now)
            .expect("idempotent")
            .is_none());
    }

    #[test]
    fn lock_expires_and_user_takeover_revokes() {
        let mut state = DriverState::default();
        let client = state.connect(None, None).expect("connect");
        let now = Instant::now();
        state
            .acquire_lock(client, None, Some(100), now)
            .expect("lock");
        assert!(state.expire_lock(now).is_none());
        let expired = state
            .expire_lock(now + Duration::from_millis(100))
            .expect("expired lock revoked");
        assert_eq!(expired.cause, RevokeCause::Expired);
        assert_eq!(expired.owner, "client-1");
        assert!(state.lock().is_none());

        state
            .acquire_lock(client, Some("占用".to_owned()), None, now)
            .expect("lock");
        let revoked = state.revoke_by_user().expect("user takeover");
        assert_eq!(revoked.cause, RevokeCause::User);
        assert_eq!(revoked.label.as_deref(), Some("占用"));
        assert!(state.revoke_by_user().is_none());
    }

    #[test]
    fn menu_registration_tracks_owner_items_and_clicks() {
        let mut state = DriverState::default();
        let client = state.connect(None, None).expect("connect");
        assert_eq!(
            state
                .register_menu(client, "alma", vec![item("open", "打开 Alma")])
                .expect("register"),
            1
        );
        assert_eq!(
            state.menu_entries(),
            vec![("alma".to_owned(), "打开 Alma".to_owned())]
        );
        let (owner_client, clicked) = state
            .clicked_menu_item("alma", "打开 Alma")
            .expect("item found");
        assert_eq!(owner_client, client);
        assert_eq!(clicked.id, "open");
        assert!(state.clicked_menu_item("alma", "不存在").is_none());

        // 重复 label 被拒绝，空列表注销。
        assert_eq!(
            state
                .register_menu(client, "alma", vec![item("a", "同名"), item("b", "同名")])
                .expect_err("duplicate label")
                .code,
            ErrorCode::InvalidField
        );
        assert_eq!(
            state
                .register_menu(client, "alma", Vec::new())
                .expect("clear"),
            0
        );
        assert!(state.menu_entries().is_empty());

        // 断开连接会清掉该连接注册的菜单。
        state
            .register_menu(client, "alma", vec![item("open", "打开")])
            .expect("register");
        state.disconnect(client);
        assert!(state.menu_entries().is_empty());
    }

    #[test]
    fn menu_owner_count_is_bounded() {
        let mut state = DriverState::default();
        let client = state.connect(None, None).expect("connect");
        for index in 0..MAX_MENU_OWNERS {
            state
                .register_menu(client, &format!("owner-{index}"), vec![item("a", "项")])
                .expect("register within capacity");
        }
        let error = state
            .register_menu(client, "owner-extra", vec![item("a", "项")])
            .expect_err("owner capacity reached");
        assert_eq!(error.code, ErrorCode::InvalidField);
    }

    #[test]
    fn snapshot_merges_protocol_state_and_host_facts() {
        let mut state = DriverState::default();
        let client = state.connect(None, None).expect("connect");
        let now = Instant::now();
        state
            .acquire_lock(client, Some("alma".to_owned()), Some(30_000), now)
            .expect("lock");
        state
            .register_menu(client, "alma", vec![item("open", "打开")])
            .expect("menu");
        state.set_work(Some(WorkSnapshot {
            state: Some("working".to_owned()),
            task: Some("翻翻 README".to_owned()),
            title: None,
            backend: "alma".to_owned(),
            bot_id: "helper".to_owned(),
            conversation_id: None,
        }));
        let facts = DriverFacts {
            companion: "pet".to_owned(),
            pets: vec![PetFacts {
                id: "cindy".to_owned(),
                sleeping: false,
                position: (12.5, 34.0),
                animation: Some("idle1".to_owned()),
                bubble_text: Some("在忙".to_owned()),
                bubble_image: Some("cat".to_owned()),
                work_bubble: Some("翻翻 README".to_owned()),
            }],
            work_state: Some("working".to_owned()),
        };
        let snapshot = state.snapshot(&facts, now + Duration::from_millis(1_000));
        assert_eq!(snapshot["companion"], json!("pet"));
        assert_eq!(snapshot["pets"][0]["id"], json!("cindy"));
        assert_eq!(snapshot["pets"][0]["position"]["x"], json!(12.5));
        assert_eq!(snapshot["pets"][0]["bubble"]["image"], json!("cat"));
        assert_eq!(snapshot["pets"][0]["work_bubble"], json!("翻翻 README"));
        assert_eq!(snapshot["lock"]["owner"], json!("alma"));
        assert_eq!(snapshot["lock"]["remaining_ms"], json!(29_000));
        assert_eq!(snapshot["menu"][0]["items"][0]["id"], json!("open"));
        assert_eq!(snapshot["work"]["state"], json!("working"));
        assert_eq!(snapshot["work"]["task"], json!("翻翻 README"));
        // 桌宠真实工作档位来自 GTK 事实，与驱动写入的记录分开。
        assert_eq!(snapshot["work"]["active_state"], json!("working"));
        assert_eq!(snapshot["clients"], json!(1));
    }

    #[test]
    fn snapshot_without_driver_work_still_reports_the_real_work_state() {
        let mut state = DriverState::default();
        state.connect(None, None).expect("connect");
        let facts = DriverFacts {
            companion: "pet".to_owned(),
            pets: Vec::new(),
            work_state: Some("waiting".to_owned()),
        };
        let snapshot = state.snapshot(&facts, Instant::now());
        assert_eq!(snapshot["work"]["state"], serde_json::Value::Null);
        assert_eq!(snapshot["work"]["task"], serde_json::Value::Null);
        assert_eq!(snapshot["work"]["active_state"], json!("waiting"));
        assert_eq!(snapshot["lock"], serde_json::Value::Null);
    }
}
