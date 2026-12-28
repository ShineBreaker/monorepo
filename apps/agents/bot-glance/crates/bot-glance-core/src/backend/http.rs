//! 仅限 loopback 的同步 HTTP 探测；用于同步后端发现契约。

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;
use url::Url;

const MAX_SYNC_RESPONSE: usize = 1024 * 1024;

pub fn parse_loopback_ip(host: &str) -> Result<IpAddr, String> {
    if host.eq_ignore_ascii_case("localhost") {
        return Ok(IpAddr::V4(Ipv4Addr::LOCALHOST));
    }
    let bare = host
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(host);
    let ip: IpAddr = bare
        .parse()
        .map_err(|_| "invalid loopback host".to_string())?;
    if !ip.is_loopback() {
        return Err("only loopback http is supported".to_string());
    }
    Ok(ip)
}

pub fn http_get_sync(base: &Url, path: &str, timeout: Duration) -> Result<(u16, Vec<u8>), String> {
    http_get_sync_with_headers(base, path, &[], timeout)
}

/// 带自定义请求头的同步 HTTP GET（供 DSH 适配器探测 DS-Bot 端点复用）。
pub fn http_get_sync_with_headers(
    base: &Url,
    path: &str,
    headers: &[(&str, &str)],
    timeout: Duration,
) -> Result<(u16, Vec<u8>), String> {
    let url = base.join(path).map_err(|error| error.to_string())?;
    if url.scheme() != "http" {
        return Err("only loopback http is supported".to_string());
    }
    let host = url.host_str().ok_or_else(|| "missing host".to_string())?;
    let port = url.port_or_known_default().unwrap_or(80);
    let ip = parse_loopback_ip(host)?;
    let address = SocketAddr::new(ip, port);
    let mut stream =
        TcpStream::connect_timeout(&address, timeout).map_err(|error| error.to_string())?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|error| error.to_string())?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|error| error.to_string())?;
    let host_header = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let mut request_path = url.path().to_owned();
    if let Some(query) = url.query() {
        request_path.push('?');
        request_path.push_str(query);
    }
    let mut request = format!(
        "GET {request_path} HTTP/1.1\r\nHost: {host_header}\r\nAccept: application/json\r\nConnection: close\r\n"
    );
    for (name, value) in headers {
        request.push_str(name);
        request.push_str(": ");
        request.push_str(value);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    stream
        .write_all(request.as_bytes())
        .map_err(|error| error.to_string())?;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => {
                buffer.extend_from_slice(&chunk[..read]);
                if buffer.len() > MAX_SYNC_RESPONSE {
                    break;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.to_string()),
        }
    }
    parse_http_response(&buffer)
}

fn parse_http_response(bytes: &[u8]) -> Result<(u16, Vec<u8>), String> {
    let Some(split) = bytes.windows(4).position(|window| window == b"\r\n\r\n") else {
        return Err("incomplete HTTP response".to_string());
    };
    let head = String::from_utf8_lossy(&bytes[..split]);
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or_else(|| "invalid HTTP status line".to_string())?;
    let mut chunked = false;
    let mut content_length = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim();
        if name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked") {
            chunked = true;
        } else if name == "content-length" {
            content_length = value.parse::<usize>().ok();
        }
    }
    let raw_body = &bytes[split + 4..];
    let body = if chunked {
        decode_chunked(raw_body)?
    } else if let Some(length) = content_length {
        raw_body[..raw_body.len().min(length)].to_vec()
    } else {
        raw_body.to_vec()
    };
    Ok((status, body))
}

pub fn decode_chunked(mut input: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    loop {
        let Some(line_end) = input.windows(2).position(|window| window == b"\r\n") else {
            return Err("truncated chunk size".to_string());
        };
        let size_line = String::from_utf8_lossy(&input[..line_end]);
        let size_text = size_line.split(';').next().unwrap_or("").trim();
        let size =
            usize::from_str_radix(size_text, 16).map_err(|_| "invalid chunk size".to_string())?;
        let body_start = line_end
            .checked_add(2)
            .ok_or_else(|| "chunk offset overflow".to_string())?;
        input = &input[body_start..];
        if size == 0 {
            break;
        }
        let chunk_end = size
            .checked_add(2)
            .ok_or_else(|| "chunk size overflow".to_string())?;
        if input.len() < chunk_end {
            return Err("truncated chunk body".to_string());
        }
        out.extend_from_slice(&input[..size]);
        input = &input[chunk_end..];
    }
    Ok(out)
}
