//! 可插拔 RPC 路由与内置 `core.*` / `debug.*` 处理器。

use std::collections::HashMap;

use nosd_protocol::{Call, ListOp, Reply, Value, PROTOCOL_VERSION};

use crate::hub::Hub;

/// RPC 处理器签名：接收请求与 Hub 上下文，返回 Reply。
pub type RpcHandler = Box<dyn for<'a> Fn(&Call, &RpcContext<'a>) -> Reply + Send + Sync>;

/// RPC 处理器可用的 Hub 上下文（只读查询与可选发布能力）。
pub struct RpcContext<'a> {
    hub: &'a Hub,
}

impl<'a> RpcContext<'a> {
    pub fn new(hub: &'a Hub) -> Self {
        Self { hub }
    }

    pub fn hub(&self) -> &'a Hub {
        self.hub
    }

    pub fn publish_snapshot(&self, topic: &str, rev: u64, state: Value) {
        self.hub.publish_snapshot(topic, rev, state);
    }

    pub fn publish_patch(
        &self,
        topic: &str,
        rev: u64,
        fields: Value,
    ) -> nosd_protocol::Result<()> {
        self.hub.publish_patch(topic, rev, fields)
    }

    pub fn publish_list_delta(
        &self,
        topic: &str,
        rev: u64,
        ops: Vec<ListOp>,
    ) -> nosd_protocol::Result<()> {
        self.hub.publish_list_delta(topic, rev, ops)
    }

    pub fn publish_event(&self, topic: &str, name: &str, payload: Value) {
        self.hub.publish_event(topic, name, payload);
    }
}

/// 方法名精确匹配优先，其次按最长前缀匹配。
pub struct RpcRouter {
    exact: HashMap<String, RpcHandler>,
    prefixes: Vec<(String, RpcHandler)>,
}

impl RpcRouter {
    pub fn new() -> Self {
        Self {
            exact: HashMap::new(),
            prefixes: Vec::new(),
        }
    }

    pub fn register<F>(&mut self, method: impl Into<String>, handler: F)
    where
        F: for<'a> Fn(&Call, &RpcContext<'a>) -> Reply + Send + Sync + 'static,
    {
        self.exact.insert(method.into(), Box::new(handler));
    }

    pub fn register_prefix<F>(&mut self, prefix: impl Into<String>, handler: F)
    where
        F: for<'a> Fn(&Call, &RpcContext<'a>) -> Reply + Send + Sync + 'static,
    {
        let prefix = prefix.into();
        self.prefixes.retain(|(existing, _)| existing != &prefix);
        self.prefixes.push((prefix, Box::new(handler)));
    }

    pub fn dispatch(&self, call: &Call, ctx: &RpcContext<'_>) -> Reply {
        let handler = self.exact.get(&call.method).or_else(|| {
            self.prefixes
                .iter()
                .filter(|(prefix, _)| call.method.starts_with(prefix))
                .max_by_key(|(prefix, _)| prefix.len())
                .map(|(_, handler)| handler)
        });
        match handler {
            Some(handler) => handler(call, ctx),
            None => error_reply(call, format!("unknown method: {}", call.method)),
        }
    }
}

impl Default for RpcRouter {
    fn default() -> Self {
        Self::new()
    }
}

pub fn ok_reply(call: &Call, result: Value) -> Reply {
    Reply {
        id: call.id,
        ok: true,
        result: Some(result),
        error: None,
    }
}

pub fn error_reply(call: &Call, error: impl Into<String>) -> Reply {
    Reply {
        id: call.id,
        ok: false,
        result: None,
        error: Some(error.into()),
    }
}

/// 注册核心只读 RPC：`core.ping`、`core.status`、`core.topics`。
pub fn register_core_rpc(router: &mut RpcRouter) {
    router.register("core.ping", handle_core_ping);
    router.register("core.status", handle_core_status);
    router.register("core.topics", handle_core_topics);
}

/// 注册集成测试驱动 RPC：`debug.publish_*`。
pub fn register_debug_rpc(router: &mut RpcRouter) {
    router.register("debug.publish_snapshot", handle_debug_publish_snapshot);
    router.register("debug.publish_patch", handle_debug_publish_patch);
    router.register("debug.publish_list_delta", handle_debug_publish_list_delta);
    router.register("debug.publish_event", handle_debug_publish_event);
}

fn handle_core_ping(call: &Call, ctx: &RpcContext<'_>) -> Reply {
    let result = Value::object([
        ("pong", Value::Bool(true)),
        ("proto", Value::Unsigned(PROTOCOL_VERSION)),
        ("pid", Value::Unsigned(u64::from(std::process::id()))),
        ("version", Value::from(ctx.hub().version().to_owned())),
    ]);
    ok_reply(call, result)
}

fn handle_core_status(call: &Call, ctx: &RpcContext<'_>) -> Reply {
    let hub = ctx.hub();
    let result = Value::object([
        ("proto", Value::Unsigned(PROTOCOL_VERSION)),
        ("version", Value::from(hub.version().to_owned())),
        ("pid", Value::Unsigned(u64::from(std::process::id()))),
        (
            "client_count",
            Value::Unsigned(hub.client_count() as u64),
        ),
        ("active_topics", Value::from(hub.active_topics())),
        ("cached_topics", Value::from(hub.cached_topics())),
    ]);
    ok_reply(call, result)
}

fn handle_core_topics(call: &Call, ctx: &RpcContext<'_>) -> Reply {
    let hub = ctx.hub();
    let result = Value::object([
        ("active", Value::from(hub.active_topics())),
        ("cached", Value::from(hub.cached_topics())),
    ]);
    ok_reply(call, result)
}

fn published_result() -> Value {
    Value::object([("published", Value::Bool(true))])
}

fn check_args(call: &Call) -> Result<(), String> {
    if matches!(&call.args, Value::Map(_)) {
        Ok(())
    } else {
        Err("args must be a map".to_owned())
    }
}

fn arg_value<'a>(call: &'a Call, key: &str) -> Result<&'a Value, String> {
    call.args
        .get(key)
        .ok_or_else(|| format!("missing argument: {key}"))
}

fn arg_text<'a>(call: &'a Call, key: &str) -> Result<&'a str, String> {
    match arg_value(call, key)? {
        Value::Text(text) => Ok(text.as_str()),
        _ => Err(format!("argument {key} must be text")),
    }
}

fn arg_u64(call: &Call, key: &str) -> Result<u64, String> {
    match arg_value(call, key)? {
        Value::Unsigned(value) => Ok(*value),
        _ => Err(format!("argument {key} must be an unsigned integer")),
    }
}

fn handle_debug_publish_snapshot(call: &Call, ctx: &RpcContext<'_>) -> Reply {
    if let Err(err) = check_args(call) {
        return error_reply(call, err);
    }
    let topic = match arg_text(call, "topic") {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    let rev = match arg_u64(call, "rev") {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    let state = match arg_value(call, "state") {
        Ok(value) => value.clone(),
        Err(err) => return error_reply(call, err),
    };
    ctx.publish_snapshot(topic, rev, state);
    ok_reply(call, published_result())
}

fn handle_debug_publish_patch(call: &Call, ctx: &RpcContext<'_>) -> Reply {
    if let Err(err) = check_args(call) {
        return error_reply(call, err);
    }
    let topic = match arg_text(call, "topic") {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    let rev = match arg_u64(call, "rev") {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    let fields = match arg_value(call, "fields") {
        Ok(value) => value.clone(),
        Err(err) => return error_reply(call, err),
    };
    match ctx.publish_patch(topic, rev, fields) {
        Ok(()) => ok_reply(call, published_result()),
        Err(err) => error_reply(call, err.to_string()),
    }
}

fn handle_debug_publish_list_delta(call: &Call, ctx: &RpcContext<'_>) -> Reply {
    if let Err(err) = check_args(call) {
        return error_reply(call, err);
    }
    let topic = match arg_text(call, "topic") {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    let rev = match arg_u64(call, "rev") {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    let ops_values = match arg_value(call, "ops") {
        Ok(Value::Array(items)) => items,
        Ok(_) => return error_reply(call, "argument ops must be an array"),
        Err(err) => return error_reply(call, err),
    };
    let mut ops = Vec::with_capacity(ops_values.len());
    for (index, value) in ops_values.iter().enumerate() {
        match ListOp::from_value(value) {
            Ok(op) => ops.push(op),
            Err(err) => return error_reply(call, format!("ops[{index}]: {err}")),
        }
    }
    match ctx.publish_list_delta(topic, rev, ops) {
        Ok(()) => ok_reply(call, published_result()),
        Err(err) => error_reply(call, err.to_string()),
    }
}

fn handle_debug_publish_event(call: &Call, ctx: &RpcContext<'_>) -> Reply {
    if let Err(err) = check_args(call) {
        return error_reply(call, err);
    }
    let topic = match arg_text(call, "topic") {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    let name = match arg_text(call, "name") {
        Ok(value) => value,
        Err(err) => return error_reply(call, err),
    };
    let payload = match arg_value(call, "payload") {
        Ok(value) => value.clone(),
        Err(err) => return error_reply(call, err),
    };
    ctx.publish_event(topic, name, payload);
    ok_reply(call, published_result())
}
