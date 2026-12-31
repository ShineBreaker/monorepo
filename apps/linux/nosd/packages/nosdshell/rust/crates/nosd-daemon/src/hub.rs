//! 多客户端订阅内核：引用计数、状态缓存、扇出与慢消费者断开。
//!
//! Hub 不做任何系统 I/O 或业务采集。各域采集器在后续块接入时，通过
//! `publish_*` 注入状态；订阅数的 0->1 / 1->0 变化通过生命周期事件通知监听者。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, RwLock};

use nosd_protocol::{
    encode_message, Event, Hello, ListDeltaMsg, ListOp, Message, PatchMsg, ProtocolError, Result,
    Snapshot, Topics, Value, Welcome, PROTOCOL_VERSION,
};

use crate::rpc::{RpcContext, RpcRouter};
use crate::state;

/// Topic 订阅生命周期事件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TopicEvent {
    /// 订阅数从 0 变为 1。
    Activated(String),
    /// 订阅数从 1 变为 0。
    Deactivated(String),
}

/// 一次客户端操作或清理引起的订阅生命周期变化。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubscriptionChange {
    pub activated: Vec<String>,
    pub deactivated: Vec<String>,
}

/// 兼容旧称。
pub type HubOutcome = SubscriptionChange;

#[derive(Clone, Debug)]
struct TopicState {
    rev: u64,
    state: Value,
}

type KickFn = Arc<dyn Fn() + Send + Sync>;

struct ClientSink {
    tx: SyncSender<Vec<u8>>,
    /// 客户端被强制移除时调用，用于关闭底层连接、唤醒阻塞的写线程。
    kick: Option<KickFn>,
}

struct HubInner {
    /// topic -> 当前订阅该 topic 的客户端 id 集合；集合大小即全局引用计数。
    subs: BTreeMap<String, HashSet<u64>>,
    /// topic -> 最近一次发布的状态与版本，供晚加入订阅者获取快照。
    states: BTreeMap<String, TopicState>,
    /// client id -> 有界出站帧队列。
    sinks: HashMap<u64, ClientSink>,
    /// 已完成 Hello/Welcome 握手的客户端。
    welcomed: HashSet<u64>,
}

/// 一条生命周期监听登记。
struct LifecycleEntry {
    id: u64,
    tx: Sender<TopicEvent>,
}

/// 生命周期监听登记表。独立加锁，使注销凭证不必回持 `Hub`（含其 `inner` 锁）。
type LifecycleRegistry = Arc<Mutex<Vec<LifecycleEntry>>>;

/// 生命周期订阅的注销凭证。
///
/// 注销（或 drop）会移除对应发送端，令阻塞在 `recv` 上的监听线程立即收到
/// `Disconnected` 并退出，因此域停机不必靠超时轮询，也不会牵连其它订阅者。
pub struct LifecycleGuard {
    registry: LifecycleRegistry,
    id: u64,
}

impl LifecycleGuard {
    /// 注销本订阅；重复调用无副作用。
    pub fn unregister(&self) {
        let mut entries = self
            .registry
            .lock()
            .expect("hub lifecycle registry lock poisoned");
        entries.retain(|entry| entry.id != self.id);
    }
}

impl Drop for LifecycleGuard {
    fn drop(&mut self) {
        self.unregister();
    }
}

/// 订阅/扇出内核。通常以 `Arc<Hub>` 在线程间共享。
pub struct Hub {
    inner: Mutex<HubInner>,
    lifecycle: LifecycleRegistry,
    next_id: AtomicU64,
    version: String,
    capabilities: Value,
    router: RwLock<RpcRouter>,
}

impl Hub {
    pub fn new(version: String, capabilities: Vec<String>) -> Self {
        let caps = Value::Array(capabilities.into_iter().map(Value::from).collect());
        let mut router = RpcRouter::new();
        crate::rpc::register_core_rpc(&mut router);
        Self {
            inner: Mutex::new(HubInner {
                subs: BTreeMap::new(),
                states: BTreeMap::new(),
                sinks: HashMap::new(),
                welcomed: HashSet::new(),
            }),
            lifecycle: Arc::new(Mutex::new(Vec::new())),
            next_id: AtomicU64::new(1),
            version,
            capabilities: caps,
            router: RwLock::new(router),
        }
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn capabilities(&self) -> &Value {
        &self.capabilities
    }

    /// 注册精确方法名的 RPC 处理器。
    pub fn register_rpc<F>(&self, method: impl Into<String>, handler: F)
    where
        F: for<'a> Fn(&nosd_protocol::Call, &RpcContext<'a>) -> nosd_protocol::Reply
            + Send
            + Sync
            + 'static,
    {
        let mut router = self.router.write().expect("rpc router lock poisoned");
        router.register(method, handler);
    }

    /// 注册按前缀匹配的 RPC 处理器。
    pub fn register_rpc_prefix<F>(&self, prefix: impl Into<String>, handler: F)
    where
        F: for<'a> Fn(&nosd_protocol::Call, &RpcContext<'a>) -> nosd_protocol::Reply
            + Send
            + Sync
            + 'static,
    {
        let mut router = self.router.write().expect("rpc router lock poisoned");
        router.register_prefix(prefix, handler);
    }

    /// 注册仅用于集成测试驱动的 `debug.*` RPC（幂等）。
    pub fn enable_debug_rpc(&self) {
        let mut router = self.router.write().expect("rpc router lock poisoned");
        crate::rpc::register_debug_rpc(&mut router);
    }

    /// 注册一个新连接及其出站队列，返回分配的 client id。
    pub fn add_client(&self, tx: SyncSender<Vec<u8>>) -> u64 {
        self.insert_client(ClientSink { tx, kick: None })
    }

    /// 注册新连接并附带强制断开回调。
    pub fn add_client_with_kick<F>(&self, tx: SyncSender<Vec<u8>>, kick: F) -> u64
    where
        F: Fn() + Send + Sync + 'static,
    {
        self.insert_client(ClientSink {
            tx,
            kick: Some(Arc::new(kick)),
        })
    }

    fn insert_client(&self, sink: ClientSink) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut inner = self.inner.lock().expect("hub lock poisoned");
        inner.sinks.insert(id, sink);
        id
    }

    /// 注册生命周期事件监听者（进程内常驻监听，无注销凭证）。
    pub fn subscribe_lifecycle(&self) -> Receiver<TopicEvent> {
        self.register_lifecycle().0
    }

    /// 注册可注销的生命周期事件监听者。
    ///
    /// 返回接收端与注销凭证：监听线程可以阻塞在 `recv` 上，凭证注销（或 drop）
    /// 会移除对应发送端，让它立即收到 `Disconnected` 并退出，无需超时轮询。
    pub fn subscribe_lifecycle_guarded(&self) -> (Receiver<TopicEvent>, LifecycleGuard) {
        let (rx, id) = self.register_lifecycle();
        (
            rx,
            LifecycleGuard {
                registry: Arc::clone(&self.lifecycle),
                id,
            },
        )
    }

    /// 把一条监听登记进生命周期表，返回接收端与登记 id。
    fn register_lifecycle(&self) -> (Receiver<TopicEvent>, u64) {
        let (tx, rx) = mpsc::channel();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.lifecycle
            .lock()
            .expect("hub lifecycle registry lock poisoned")
            .push(LifecycleEntry { id, tx });
        (rx, id)
    }

    /// 连接断开时清理其全部订阅与队列，返回并广播归零的 topic。
    pub fn remove_client(&self, client: u64) -> SubscriptionChange {
        let mut inner = self.inner.lock().expect("hub lock poisoned");
        let change = remove_client_locked(&mut inner, client);
        emit_change(&self.lifecycle, &change);
        change
    }

    /// 关闭全部客户端连接并清理订阅（daemon 停服时使用）。
    pub fn remove_all_clients(&self) -> SubscriptionChange {
        let mut inner = self.inner.lock().expect("hub lock poisoned");
        let clients: Vec<u64> = inner.sinks.keys().copied().collect();
        let mut change = SubscriptionChange::default();
        for client in clients {
            let removed = remove_client_locked(&mut inner, client);
            change.activated.extend(removed.activated);
            change.deactivated.extend(removed.deactivated);
        }
        emit_change(&self.lifecycle, &change);
        change
    }

    /// 处理一条来自客户端的消息。
    pub fn handle(&self, client: u64, msg: Message) -> Result<SubscriptionChange> {
        match msg {
            Message::Hello(Hello { proto, .. }) => {
                if proto != PROTOCOL_VERSION {
                    return Err(ProtocolError::UnsupportedVersion(proto));
                }
                let mut inner = self.inner.lock().expect("hub lock poisoned");
                inner.welcomed.insert(client);
                let welcome = Message::Welcome(Welcome {
                    proto: PROTOCOL_VERSION,
                    version: self.version.clone(),
                    capabilities: self.capabilities.clone(),
                });
                let mut change = SubscriptionChange::default();
                if let Err(removed) = send_to_locked(&mut inner, client, &welcome) {
                    change.deactivated.extend(removed.deactivated);
                    change.activated.extend(removed.activated);
                }
                emit_change(&self.lifecycle, &change);
                Ok(change)
            }
            Message::Sub(Topics { topics }) => {
                let mut inner = self.inner.lock().expect("hub lock poisoned");
                require_welcomed(&inner, client)?;
                let mut change = SubscriptionChange::default();
                let mut seen = HashSet::new();
                for topic in topics {
                    if !seen.insert(topic.clone()) {
                        continue;
                    }
                    let activated = {
                        let set = inner.subs.entry(topic.clone()).or_default();
                        let inserted = set.insert(client);
                        inserted && set.len() == 1
                    };
                    if activated {
                        change.activated.push(topic.clone());
                    }
                    let snapshot = inner.states.get(&topic).map(|ts| {
                        Message::Snapshot(Snapshot {
                            topic: topic.clone(),
                            rev: ts.rev,
                            state: ts.state.clone(),
                        })
                    });
                    if let Some(snapshot) = snapshot {
                        if let Err(removed) = send_to_locked(&mut inner, client, &snapshot) {
                            change.deactivated.extend(removed.deactivated);
                            change.activated.extend(removed.activated);
                            break;
                        }
                    }
                }
                emit_change(&self.lifecycle, &change);
                Ok(change)
            }
            Message::Unsub(Topics { topics }) => {
                let mut inner = self.inner.lock().expect("hub lock poisoned");
                require_welcomed(&inner, client)?;
                let mut change = SubscriptionChange::default();
                for topic in topics {
                    let mut deactivated = false;
                    if let Some(set) = inner.subs.get_mut(&topic) {
                        if set.remove(&client) && set.is_empty() {
                            deactivated = true;
                        }
                    }
                    if deactivated {
                        inner.subs.remove(&topic);
                        change.deactivated.push(topic);
                    }
                }
                emit_change(&self.lifecycle, &change);
                Ok(change)
            }
            Message::Call(call) => {
                {
                    let inner = self.inner.lock().expect("hub lock poisoned");
                    require_welcomed(&inner, client)?;
                }
                let reply = self.dispatch_call(&call);
                let mut inner = self.inner.lock().expect("hub lock poisoned");
                let mut change = SubscriptionChange::default();
                if let Err(removed) = send_to_locked(&mut inner, client, &reply) {
                    change.deactivated.extend(removed.deactivated);
                    change.activated.extend(removed.activated);
                }
                emit_change(&self.lifecycle, &change);
                Ok(change)
            }
            // 以下消息是 daemon -> client 方向，客户端无权发送。
            Message::Welcome(_)
            | Message::Snapshot(_)
            | Message::Patch(_)
            | Message::ListDelta(_)
            | Message::Reply(_)
            | Message::Event(_) => Err(ProtocolError::InvalidMessage(
                "unexpected daemon-to-client message from client",
            )),
        }
    }

    fn dispatch_call(&self, call: &nosd_protocol::Call) -> Message {
        let router = self.router.read().expect("rpc router lock poisoned");
        let ctx = RpcContext::new(self);
        Message::Reply(router.dispatch(call, &ctx))
    }

    /// 发布全量快照：更新缓存并扇出给当前订阅者。
    pub fn publish_snapshot(&self, topic: &str, rev: u64, state: Value) {
        let mut inner = self.inner.lock().expect("hub lock poisoned");
        inner.states.insert(
            topic.to_owned(),
            TopicState {
                rev,
                state: state.clone(),
            },
        );
        let msg = Message::Snapshot(Snapshot {
            topic: topic.to_owned(),
            rev,
            state,
        });
        fanout_locked(&mut inner, &self.lifecycle, topic, &msg);
    }

    /// 发布标量字段 patch：合并进缓存后扇出。
    pub fn publish_patch(&self, topic: &str, rev: u64, fields: Value) -> Result<()> {
        if !matches!(&fields, Value::Map(_)) {
            return Err(ProtocolError::InvalidMessage(
                "patch fields must be a map",
            ));
        }
        let mut inner = self.inner.lock().expect("hub lock poisoned");
        let msg = {
            let ts = inner
                .states
                .entry(topic.to_owned())
                .or_insert_with(|| TopicState {
                    rev: 0,
                    state: state::empty_state(),
                });
            state::apply_patch(&mut ts.state, &fields)?;
            ts.rev = rev;
            Message::Patch(PatchMsg {
                topic: topic.to_owned(),
                rev,
                fields,
            })
        };
        fanout_locked(&mut inner, &self.lifecycle, topic, &msg);
        Ok(())
    }

    /// 发布列表增量：合并进缓存 rows 后扇出。
    pub fn publish_list_delta(&self, topic: &str, rev: u64, ops: Vec<ListOp>) -> Result<()> {
        let mut inner = self.inner.lock().expect("hub lock poisoned");
        let msg = {
            let ts = inner
                .states
                .entry(topic.to_owned())
                .or_insert_with(|| TopicState {
                    rev: 0,
                    state: state::empty_state(),
                });
            state::apply_list_ops(&mut ts.state, &ops)?;
            ts.rev = rev;
            Message::ListDelta(ListDeltaMsg {
                topic: topic.to_owned(),
                rev,
                ops,
            })
        };
        fanout_locked(&mut inner, &self.lifecycle, topic, &msg);
        Ok(())
    }

    /// 发布一次性事件（不缓存、不重放）。
    pub fn publish_event(&self, topic: &str, name: &str, payload: Value) {
        let msg = Message::Event(Event {
            topic: topic.to_owned(),
            name: name.to_owned(),
            payload,
        });
        let mut inner = self.inner.lock().expect("hub lock poisoned");
        fanout_locked(&mut inner, &self.lifecycle, topic, &msg);
    }

    /// 当前某 topic 的全局订阅者数量。
    pub fn subscription_count(&self, topic: &str) -> usize {
        let inner = self.inner.lock().expect("hub lock poisoned");
        inner.subs.get(topic).map(|s| s.len()).unwrap_or(0)
    }

    /// 当前连接的客户端数量。
    pub fn client_count(&self) -> usize {
        let inner = self.inner.lock().expect("hub lock poisoned");
        inner.sinks.len()
    }

    /// 所有仍有订阅者的 topic。
    pub fn active_topics(&self) -> Vec<String> {
        let inner = self.inner.lock().expect("hub lock poisoned");
        inner
            .subs
            .iter()
            .filter(|(_, set)| !set.is_empty())
            .map(|(topic, _)| topic.clone())
            .collect()
    }

    /// 所有已缓存状态的 topic。
    pub fn cached_topics(&self) -> Vec<String> {
        let inner = self.inner.lock().expect("hub lock poisoned");
        inner.states.keys().cloned().collect()
    }

    /// 读取缓存状态（测试与晚加入快照用）。
    pub fn cached_state(&self, topic: &str) -> Option<(u64, Value)> {
        let inner = self.inner.lock().expect("hub lock poisoned");
        inner
            .states
            .get(topic)
            .map(|ts| (ts.rev, ts.state.clone()))
    }
}

fn require_welcomed(inner: &HubInner, client: u64) -> Result<()> {
    if inner.welcomed.contains(&client) {
        Ok(())
    } else {
        Err(ProtocolError::InvalidMessage(
            "hello handshake required before subscribing",
        ))
    }
}

/// 向单个客户端入队一帧；队列满或断开时移除该客户端并返回其订阅变化。
fn send_to_locked(
    inner: &mut HubInner,
    client: u64,
    msg: &Message,
) -> std::result::Result<(), SubscriptionChange> {
    let Ok(frame) = encode_message(msg) else {
        return Err(remove_client_locked(inner, client));
    };
    let failed = match inner.sinks.get(&client) {
        Some(sink) => match sink.tx.try_send(frame) {
            Ok(()) => false,
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => true,
        },
        None => true,
    };
    if failed {
        Err(remove_client_locked(inner, client))
    } else {
        Ok(())
    }
}

/// 向某 topic 的全部订阅者扇出；慢/死客户端在入队失败时被移除并广播失活。
fn fanout_locked(
    inner: &mut HubInner,
    lifecycle: &LifecycleRegistry,
    topic: &str,
    msg: &Message,
) {
    let Ok(frame) = encode_message(msg) else {
        return;
    };
    let subscribers: Vec<u64> = inner
        .subs
        .get(topic)
        .map(|set| set.iter().copied().collect())
        .unwrap_or_default();
    let mut dead = Vec::new();
    for client in subscribers {
        let delivered = match inner.sinks.get(&client) {
            Some(sink) => match sink.tx.try_send(frame.clone()) {
                Ok(()) => true,
                Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => false,
            },
            None => false,
        };
        if !delivered {
            dead.push(client);
        }
    }
    if dead.is_empty() {
        return;
    }
    let mut change = SubscriptionChange::default();
    for client in dead {
        let removed = remove_client_locked(inner, client);
        change.activated.extend(removed.activated);
        change.deactivated.extend(removed.deactivated);
    }
    emit_change(lifecycle, &change);
}

fn remove_client_locked(inner: &mut HubInner, client: u64) -> SubscriptionChange {
    let sink = inner.sinks.remove(&client);
    inner.welcomed.remove(&client);
    let mut change = SubscriptionChange::default();
    for (topic, set) in inner.subs.iter_mut() {
        if set.remove(&client) && set.is_empty() {
            change.deactivated.push(topic.clone());
        }
    }
    inner.subs.retain(|_, set| !set.is_empty());
    if let Some(sink) = sink {
        if let Some(kick) = &sink.kick {
            kick();
        }
        drop(sink.tx);
    }
    change
}

fn emit_change(lifecycle: &LifecycleRegistry, change: &SubscriptionChange) {
    if change.activated.is_empty() && change.deactivated.is_empty() {
        return;
    }
    let mut entries = lifecycle
        .lock()
        .expect("hub lifecycle registry lock poisoned");
    for event in change
        .activated
        .iter()
        .cloned()
        .map(TopicEvent::Activated)
        .chain(change.deactivated.iter().cloned().map(TopicEvent::Deactivated))
    {
        entries.retain(|entry| entry.tx.send(event.clone()).is_ok());
    }
}

/// 便于 server 以 Arc 共享 Hub。
pub type SharedHub = Arc<Hub>;
