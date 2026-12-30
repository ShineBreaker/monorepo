//! Topic 状态根的纯合并逻辑。
//!
//! 每个 topic 在 Hub 内对应一个 Map 状态根：标量字段直接放在顶层，
//! 列表 topic 的行数组放在 "rows" 键下。patch 做顶层浅合并，
//! list_delta 按 key 增量维护 rows。这些函数只改缓存状态，
//! 实时扇出的仍是原始协议消息，因此 C++ 桥接可以按 ops 做精确更新。

use nosd_protocol::{ListOp, ProtocolError, Result, Value};

/// 确保值是 Map；对象 topic 的状态根始终是 Map。
pub fn ensure_map(value: &mut Value) {
    if !matches!(value, Value::Map(_)) {
        *value = Value::Map(Vec::new());
    }
}

/// 浅合并一个 patch 的 fields 到状态根。
///
/// fields 必须是 Map。同文本键以新值覆盖，并保持键唯一。
pub fn apply_patch(state: &mut Value, fields: &Value) -> Result<()> {
    let fields = match fields {
        Value::Map(entries) => entries,
        _ => return Err(ProtocolError::InvalidMessage("patch fields must be a map")),
    };
    ensure_map(state);
    let entries = match state {
        Value::Map(e) => e,
        _ => unreachable!("ensure_map guarantees a Map"),
    };
    for (key, val) in fields {
        if let Value::Text(k) = key {
            entries.retain(|(existing, _)| !matches!(existing, Value::Text(s) if s == k));
        }
        entries.push((key.clone(), val.clone()));
    }
    Ok(())
}

/// 取得状态根中的 rows 数组，不存在则初始化为空数组。
pub fn rows_mut(state: &mut Value) -> &mut Vec<Value> {
    ensure_map(state);
    let entries = match state {
        Value::Map(e) => e,
        _ => unreachable!(),
    };
    let pos = entries
        .iter()
        .position(|(k, _)| matches!(k, Value::Text(s) if s == "rows"));
    if let Some(i) = pos {
        if !matches!(entries[i].1, Value::Array(_)) {
            entries[i].1 = Value::Array(Vec::new());
        }
        match &mut entries[i].1 {
            Value::Array(a) => a,
            _ => unreachable!(),
        }
    } else {
        entries.push((Value::Text("rows".to_owned()), Value::Array(Vec::new())));
        let last = entries.len() - 1;
        match &mut entries[last].1 {
            Value::Array(a) => a,
            _ => unreachable!(),
        }
    }
}

fn row_key(row: &Value) -> Option<&str> {
    match row.get("key")? {
        Value::Text(s) => Some(s.as_str()),
        _ => None,
    }
}

fn find_row_index(rows: &[Value], key: &str) -> Option<usize> {
    rows.iter().position(|row| row_key(row) == Some(key))
}

/// 把元素从 from 移动到最终行位置 to（越界自动夹紧）。
///
/// 协议中的 index 表示移动完成后该行所处的最终下标；先 remove 再 insert
/// 到同一目标下标，即可同时覆盖向前与向后移动。
fn move_to(rows: &mut Vec<Value>, from: usize, to: usize) {
    if from >= rows.len() {
        return;
    }
    let item = rows.remove(from);
    let insert_pos = to.min(rows.len());
    rows.insert(insert_pos, item);
}

/// 按顺序应用一组列表增量到 rows。
///
/// 找不到目标 key 的 remove/move/patch 会被幂等跳过，以容忍乱序或重复 delta。
pub fn apply_list_ops(state: &mut Value, ops: &[ListOp]) -> Result<()> {
    let rows = rows_mut(state);
    for op in ops {
        match op {
            ListOp::Reset { rows: new_rows } => {
                *rows = new_rows.clone();
            }
            ListOp::Upsert { key, index, row } => {
                match find_row_index(rows, key) {
                    Some(i) => {
                        rows[i] = row.clone();
                        if let Some(target) = index {
                            move_to(rows, i, (*target as usize).min(usize::MAX));
                        }
                    }
                    None => {
                        let at = index
                            .map(|i| (i as usize).min(rows.len()))
                            .unwrap_or(rows.len());
                        rows.insert(at, row.clone());
                    }
                }
            }
            ListOp::Remove { key } => {
                if let Some(i) = find_row_index(rows, key) {
                    rows.remove(i);
                }
            }
            ListOp::Move { key, index } => {
                if let Some(i) = find_row_index(rows, key) {
                    move_to(rows, i, (*index as usize).min(usize::MAX));
                }
            }
            ListOp::Patch { key, fields } => {
                if let Some(i) = find_row_index(rows, key) {
                    let mut row = rows[i].clone();
                    if apply_patch(&mut row, fields).is_ok() {
                        rows[i] = row;
                    }
                }
            }
        }
    }
    Ok(())
}

/// 构造一个空的对象状态根。
pub fn empty_state() -> Value {
    Value::Map(Vec::new())
}
