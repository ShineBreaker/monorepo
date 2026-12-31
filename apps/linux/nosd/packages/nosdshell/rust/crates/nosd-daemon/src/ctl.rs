//! nosdctl 客户端与 ctl 子命令实现。

use std::io::{self, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process;

use nosd_protocol::{
    read_message, write_message, Call, Hello, Message, Reply, Topics, Value, PROTOCOL_VERSION,
};

use crate::json;
use crate::server::resolve_socket_path;

const CTL_USAGE: &str = "\
用法:
  nosd-daemon ctl [--socket PATH] [--trace] ping
  nosd-daemon ctl [--socket PATH] [--trace] status
  nosd-daemon ctl [--socket PATH] [--trace] topics
  nosd-daemon ctl [--socket PATH] [--trace] call <method> [json_args]
  nosd-daemon ctl [--socket PATH] [--trace] sub <topic>... [--count N]
  nosdctl [--socket PATH] [--trace] <command>

选项:
  --socket PATH   覆盖 socket 路径（优先级高于 NOSD_DAEMON_SOCKET 与 XDG_RUNTIME_DIR）
  --trace         把收到的每条协议消息以单行 JSON 打印到 stderr
  --count N       sub 收到 N 条消息后退出
  -h, --help      显示帮助
  -V, --version   显示版本";

/// 到 nosd-daemon 的 UDS 客户端。
pub struct CtlClient {
    stream: UnixStream,
    trace: bool,
}

impl CtlClient {
    pub fn connect(path: &Path) -> Result<Self, String> {
        Self::connect_with_trace(path, false)
    }

    pub fn connect_with_trace(path: &Path, trace: bool) -> Result<Self, String> {
        let stream = UnixStream::connect(path)
            .map_err(|err| format!("connect {}: {err}", path.display()))?;
        let mut client = Self { stream, trace };
        client.handshake()?;
        Ok(client)
    }

    pub fn handshake(&mut self) -> Result<(), String> {
        let hello = Message::Hello(Hello {
            proto: PROTOCOL_VERSION,
            client: "nosdctl".to_owned(),
            pid: u64::from(process::id()),
        });
        self.send(&hello)?;
        match self.read()? {
            Message::Welcome(welcome) => {
                if welcome.proto != PROTOCOL_VERSION {
                    return Err(format!(
                        "server protocol version {} is not supported (expected {})",
                        welcome.proto, PROTOCOL_VERSION
                    ));
                }
                Ok(())
            }
            other => Err(format!(
                "expected welcome, got {}",
                json::to_string(&other.to_value())
            )),
        }
    }

    fn send(&mut self, message: &Message) -> Result<(), String> {
        write_message(&mut self.stream, message)
            .map_err(|err| format!("write message: {err}"))
    }

    fn read(&mut self) -> Result<Message, String> {
        let message =
            read_message(&mut self.stream).map_err(|err| format!("read message: {err}"))?;
        if self.trace {
            eprintln!("{}", json::to_string(&message.to_value()));
        }
        Ok(message)
    }

    pub fn subscribe(&mut self, topics: &[String]) -> Result<(), String> {
        self.send(&Message::Sub(Topics {
            topics: topics.to_vec(),
        }))
    }

    pub fn read_message(&mut self) -> Result<Message, String> {
        self.read()
    }

    pub fn call_reply(&mut self, id: u64, method: &str, args: Value) -> Result<Reply, String> {
        self.send(&Message::Call(Call {
            id,
            method: method.to_owned(),
            args,
        }))?;
        match self.read()? {
            Message::Reply(reply) => {
                if reply.id != id {
                    return Err(format!(
                        "unexpected reply id {} (expected {id})",
                        reply.id
                    ));
                }
                Ok(reply)
            }
            other => Err(format!(
                "unexpected message while waiting for reply: {}",
                json::to_string(&other.to_value())
            )),
        }
    }

    pub fn call(&mut self, id: u64, method: &str, args: Value) -> Result<Value, String> {
        let reply = self.call_reply(id, method, args)?;
        if reply.ok {
            Ok(reply.result.unwrap_or(Value::Null))
        } else {
            Err(reply
                .error
                .unwrap_or_else(|| format!("RPC {method} failed")))
        }
    }
}

fn empty_args() -> Value {
    Value::Map(Vec::new())
}

/// 解析并执行 ctl 子命令参数（不含 `ctl` 本身）。
pub fn run(args: &[String]) -> Result<(), String> {
    let mut socket: Option<PathBuf> = None;
    let mut trace = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--socket" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--socket requires a path".to_owned())?;
                socket = Some(PathBuf::from(value));
            }
            value if value.starts_with("--socket=") => {
                socket = Some(PathBuf::from(&value["--socket=".len()..]));
            }
            "--trace" => trace = true,
            "-h" | "--help" => {
                println!("{CTL_USAGE}");
                return Ok(());
            }
            "-V" | "--version" => {
                println!("nosd-daemon {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            _ => break,
        }
        index += 1;
    }
    let command = args
        .get(index)
        .map(String::as_str)
        .ok_or_else(|| format!("missing ctl command\n\n{CTL_USAGE}"))?;
    let rest = &args[index + 1..];
    let socket_path = resolve_socket_path(socket);
    match command {
        "ping" => run_simple_call(&socket_path, trace, rest, "core.ping"),
        "status" => run_simple_call(&socket_path, trace, rest, "core.status"),
        "topics" => run_simple_call(&socket_path, trace, rest, "core.topics"),
        "call" => run_call(&socket_path, trace, rest),
        "sub" => run_sub(&socket_path, trace, rest),
        other => Err(format!("unknown ctl command: {other}\n\n{CTL_USAGE}")),
    }
}

fn run_simple_call(
    socket_path: &Path,
    trace: bool,
    rest: &[String],
    method: &str,
) -> Result<(), String> {
    if let Some(arg) = rest.first() {
        return Err(format!("unexpected argument for {method}: {arg}"));
    }
    let mut client = CtlClient::connect_with_trace(socket_path, trace)?;
    let result = client.call(1, method, empty_args())?;
    println!("{}", json::to_pretty_string(&result));
    Ok(())
}

fn run_call(socket_path: &Path, trace: bool, rest: &[String]) -> Result<(), String> {
    let method = rest
        .first()
        .ok_or_else(|| "call requires <method> [json_args]".to_owned())?;
    if rest.len() > 2 {
        return Err("call accepts at most <method> and [json_args]".to_owned());
    }
    let args = match rest.get(1) {
        Some(raw) => json::parse(raw).map_err(|err| format!("invalid json_args: {err}"))?,
        None => empty_args(),
    };
    let mut client = CtlClient::connect_with_trace(socket_path, trace)?;
    let result = client.call(1, method, args)?;
    println!("{}", json::to_pretty_string(&result));
    Ok(())
}

fn parse_count(raw: &str) -> Result<u64, String> {
    raw.parse::<u64>()
        .map_err(|_| format!("invalid --count value: {raw}"))
}

fn run_sub(socket_path: &Path, trace: bool, rest: &[String]) -> Result<(), String> {
    let mut topics = Vec::new();
    let mut count: Option<u64> = None;
    let mut index = 0;
    while index < rest.len() {
        let arg = &rest[index];
        if arg == "--count" {
            index += 1;
            let value = rest
                .get(index)
                .ok_or_else(|| "--count requires a number".to_owned())?;
            count = Some(parse_count(value)?);
        } else if let Some(value) = arg.strip_prefix("--count=") {
            count = Some(parse_count(value)?);
        } else if arg == "-h" || arg == "--help" {
            println!("{CTL_USAGE}");
            return Ok(());
        } else if arg.starts_with("--") {
            return Err(format!("unknown sub option: {arg}"));
        } else {
            topics.push(arg.clone());
        }
        index += 1;
    }
    if topics.is_empty() {
        return Err("sub requires at least one topic".to_owned());
    }
    let mut client = CtlClient::connect_with_trace(socket_path, trace)?;
    client.subscribe(&topics)?;
    if count == Some(0) {
        return Ok(());
    }
    let stdout = io::stdout();
    let mut out = stdout.lock();
    let mut received: u64 = 0;
    loop {
        if let Some(limit) = count {
            if received >= limit {
                break;
            }
        }
        let message = client.read_message()?;
        writeln!(out, "{}", json::to_string(&message.to_value()))
            .map_err(|err| format!("write stdout: {err}"))?;
        out.flush().map_err(|err| format!("flush stdout: {err}"))?;
        received += 1;
    }
    Ok(())
}
