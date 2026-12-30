#![forbid(unsafe_code)]

//! nosd-daemon 内核：UDS 多客户端接入、Topic 订阅引用计数、状态扇出与 RPC 路由。
//!
//! 本 crate 当前只包含传输/订阅内核与最小 ctl；各系统域（network、bluetooth、
//! compositor 等）与旧 nosd-helpers 子命令在后续块接入，不在此处放业务逻辑。

pub mod bluetooth;
pub mod calendar;
pub mod clipboard;
pub mod compositor;
pub mod config;
pub mod ctl;
pub mod fonts;
pub mod hardware;
pub mod helpers;
pub mod hub;
pub mod imaging;
pub mod json;
pub mod network;
pub mod notifications;
pub mod rpc;
pub mod runtime;
pub mod search;
pub mod server;
pub mod spectrum;
pub mod state;
pub(crate) mod support;
pub mod sysstat;
pub mod weather;

pub use hub::{Hub, HubOutcome, SharedHub, SubscriptionChange, TopicEvent};
pub use rpc::{RpcContext, RpcRouter};
pub use server::{Server, ServerConfig, ServerHandle};
