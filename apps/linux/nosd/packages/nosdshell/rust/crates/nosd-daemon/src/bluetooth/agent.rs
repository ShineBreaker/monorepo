#![forbid(unsafe_code)]

//! 原生 BlueZ `org.bluez.Agent1` 配对代理与 PIN 请求状态机。
//!
//! 与原 `nosd-helpers bluetooth-pair`（bluetoothctl PTY 脚本）保持同等语义：
//! 确认/授权类请求自动同意；需要 PIN/passkey 时挂起并通过 RPC 等用户输入，
//! 45 秒超时或 BlueZ Cancel 时返回 `org.bluez.Error.Canceled`。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::oneshot;
use zbus::zvariant::ObjectPath;

use super::model::{address_from_path, normalize_address};

pub const AGENT_PATH: &str = "/org/nosdshell/BluezAgent";
pub const AGENT_CAPABILITY: &str = "KeyboardDisplay";
pub const PIN_TIMEOUT: Duration = Duration::from_secs(45);

/// 配对 PIN 请求的最终结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PinResult {
    Pin(String),
    Canceled,
}

/// PIN 状态变化观察者（把 pinRequired 等字段同步到 `bluetooth.state`）。
pub trait PinObserver: Send + Sync {
    fn pin_required(&self, address: &str, name: &str);
    fn pin_cleared(&self);
}

struct PendingPin {
    id: u64,
    address: String,
    name: String,
    reply: oneshot::Sender<PinResult>,
}

/// 单挂起请求的 PIN 代理状态机；RPC 线程、Agent1 D-Bus 方法与超时任务共享。
pub struct PinBroker {
    runtime: Handle,
    timeout: Duration,
    observer: Arc<dyn PinObserver>,
    next_id: AtomicU64,
    pending: Mutex<Option<PendingPin>>,
}

impl PinBroker {
    pub fn new(runtime: Handle, timeout: Duration, observer: Arc<dyn PinObserver>) -> Self {
        Self {
            runtime,
            timeout,
            observer,
            next_id: AtomicU64::new(0),
            pending: Mutex::new(None),
        }
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// 挂起一个 PIN 请求并等待 `submit_pin` / `cancel` / 超时给出结果。
    pub async fn request_pin(self: &Arc<Self>, address: String, name: String) -> PinResult {
        let address = normalize_address(&address);
        let (tx, rx) = oneshot::channel();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let previous = {
            let mut pending = self.pending.lock().expect("pin broker lock poisoned");
            pending.replace(PendingPin {
                id,
                address: address.clone(),
                name: name.clone(),
                reply: tx,
            })
        };
        if let Some(previous) = previous {
            self.observer.pin_cleared();
            let _ = previous.reply.send(PinResult::Canceled);
        }
        self.observer.pin_required(&address, &name);

        let timeout = self.timeout;
        let broker = Arc::clone(self);
        let timeout_task = self.runtime.spawn(async move {
            tokio::time::sleep(timeout).await;
            broker.expire(id);
        });

        let result = match rx.await {
            Ok(result) => result,
            Err(_) => PinResult::Canceled,
        };
        timeout_task.abort();
        self.clear_if_current(id);
        result
    }

    /// 提交用户输入的 PIN；地址必须与当前挂起请求匹配。
    pub fn submit_pin(&self, address: &str, pin: String) -> Result<(), String> {
        let address = normalize_address(address);
        let pin = pin.trim();
        if pin.is_empty() {
            return Err("PIN must not be empty".to_owned());
        }
        let pending = {
            let mut slot = self.pending.lock().expect("pin broker lock poisoned");
            match slot.as_ref() {
                None => return Err("no pending PIN request".to_owned()),
                Some(current) if current.address != address => {
                    return Err(format!("no pending PIN request for {address}"));
                }
                Some(_) => slot.take().expect("checked pending PIN exists"),
            }
        };
        self.observer.pin_cleared();
        let _ = pending.reply.send(PinResult::Pin(pin.to_owned()));
        Ok(())
    }

    /// 取消任意挂起请求（BlueZ `Cancel` / `Release` 以及 RPC 取消路径）。
    pub fn cancel(&self) -> bool {
        self.cancel_matching(None)
    }

    /// 仅取消指定地址的挂起请求。
    pub fn cancel_for(&self, address: &str) -> bool {
        let address = normalize_address(address);
        self.cancel_matching(Some(&address))
    }

    /// 处理超时任务；过期的 id 不会影响后来发起的新请求。
    pub fn expire(&self, id: u64) {
        let pending = {
            let mut slot = self.pending.lock().expect("pin broker lock poisoned");
            let matches = matches!(slot.as_ref(), Some(current) if current.id == id);
            if matches {
                slot.take()
            } else {
                None
            }
        };
        let Some(pending) = pending else {
            return;
        };
        self.observer.pin_cleared();
        let _ = pending.reply.send(PinResult::Canceled);
    }

    /// 测试/调试用：查询当前挂起请求的 (address, name)。
    pub fn pending(&self) -> Option<(String, String)> {
        let slot = self.pending.lock().expect("pin broker lock poisoned");
        slot.as_ref()
            .map(|current| (current.address.clone(), current.name.clone()))
    }

    fn cancel_matching(&self, address: Option<&str>) -> bool {
        let pending = {
            let mut slot = self.pending.lock().expect("pin broker lock poisoned");
            let matches = match (slot.as_ref(), address) {
                (None, _) => false,
                (Some(_), None) => true,
                (Some(current), Some(address)) => current.address == address,
            };
            if matches {
                slot.take()
            } else {
                None
            }
        };
        let Some(pending) = pending else {
            return false;
        };
        self.observer.pin_cleared();
        let _ = pending.reply.send(PinResult::Canceled);
        true
    }

    /// 请求正常结束后兜底清理（避免外层 sender 被意外丢弃时残留挂起状态）。
    fn clear_if_current(&self, id: u64) {
        let pending = {
            let mut slot = self.pending.lock().expect("pin broker lock poisoned");
            let matches = matches!(slot.as_ref(), Some(current) if current.id == id);
            if matches {
                slot.take()
            } else {
                None
            }
        };
        if let Some(pending) = pending {
            self.observer.pin_cleared();
            let _ = pending.reply.send(PinResult::Canceled);
        }
    }
}

/// BlueZ 错误映射（`org.bluez.Error.Canceled` 等）。
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
pub enum BluezError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Canceled(String),
    Rejected(String),
    Failed(String),
}

pub type DeviceResolver = Arc<dyn Fn(&str) -> (String, String) + Send + Sync>;

/// `org.bluez.Agent1` 的 zbus 接口实现。
pub struct BluezAgent {
    broker: Arc<PinBroker>,
    resolver: DeviceResolver,
}

impl BluezAgent {
    pub fn new(broker: Arc<PinBroker>, resolver: DeviceResolver) -> Self {
        Self { broker, resolver }
    }

    /// 无状态表时的回退解析：地址从对象路径推导，名称回退为空串。
    pub fn with_fallback(broker: Arc<PinBroker>) -> Self {
        let resolver: DeviceResolver = Arc::new(|path| {
            let address = address_from_path(path).unwrap_or_default();
            (address.clone(), address)
        });
        Self::new(broker, resolver)
    }

    fn resolve(&self, device: &ObjectPath<'_>) -> (String, String) {
        (self.resolver)(device.as_str())
    }
}

#[zbus::interface(name = "org.bluez.Agent1")]
impl BluezAgent {
    fn release(&self) {
        self.broker.cancel();
    }

    async fn request_pin_code(
        &self,
        device: ObjectPath<'_>,
    ) -> Result<String, BluezError> {
        let (address, name) = self.resolve(&device);
        match self.broker.request_pin(address, name).await {
            PinResult::Pin(pin) => Ok(pin),
            PinResult::Canceled => Err(BluezError::Canceled(
                "PIN request canceled or timed out".to_owned(),
            )),
        }
    }

    fn display_pin_code(&self, _device: ObjectPath<'_>, _pincode: &str) {}

    async fn request_passkey(&self, device: ObjectPath<'_>) -> Result<u32, BluezError> {
        let (address, name) = self.resolve(&device);
        match self.broker.request_pin(address, name).await {
            PinResult::Pin(pin) => pin.trim().parse::<u32>().map_err(|_| {
                BluezError::Rejected("passkey must be a non-negative integer".to_owned())
            }),
            PinResult::Canceled => Err(BluezError::Canceled(
                "passkey request canceled or timed out".to_owned(),
            )),
        }
    }

    fn display_passkey(&self, _device: ObjectPath<'_>, _passkey: u32, _entered: u16) {}

    /// 确认类请求自动同意（对应原 bluetoothctl 脚本发送 `yes`）。
    fn request_confirmation(
        &self,
        _device: ObjectPath<'_>,
        _passkey: u32,
    ) -> Result<(), BluezError> {
        Ok(())
    }

    fn request_authorization(&self, _device: ObjectPath<'_>) -> Result<(), BluezError> {
        Ok(())
    }

    fn authorize_service(
        &self,
        _device: ObjectPath<'_>,
        _uuid: &str,
    ) -> Result<(), BluezError> {
        Ok(())
    }

    fn cancel(&self) {
        self.broker.cancel();
    }
}
