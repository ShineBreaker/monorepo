//! 内置 UDisks2 存储域：ObjectManager 订阅、statvfs 用量与挂载/卸载/弹出 RPC。

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nosd_protocol::{Call, ListOp, Value};

use crate::hub::SharedHub;
use crate::rpc::{error_reply, ok_reply};

use super::{
    arg_text, changed_fields, check_args, connect_system_async, connect_system_blocking,
    name_has_owner_async, name_has_owner_blocking, next_stream, prop_bool, prop_bytes,
    prop_string, prop_u64, wait_shutdown, DbusProps, HardwareOptions, TOPIC_STORAGE,
};

pub type ManagedObjects = HashMap<zbus::zvariant::OwnedObjectPath, HashMap<String, DbusProps>>;

const UDISKS_SERVICE: &str = "org.freedesktop.UDisks2";
const UDISKS_PATH: &str = "/org/freedesktop/UDisks2";
const BLOCK_IFACE: &str = "org.freedesktop.UDisks2.Block";
const FILESYSTEM_IFACE: &str = "org.freedesktop.UDisks2.Filesystem";
const DRIVE_IFACE: &str = "org.freedesktop.UDisks2.Drive";
const OBJECT_MANAGER_IFACE: &str = "org.freedesktop.DBus.ObjectManager";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FilesystemUsage {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub used_percent: u32,
}

/// 直接用 rustix::fs::statvfs 获取挂载点用量（零 df 子进程）。
pub fn statvfs_usage(path: &Path) -> Option<FilesystemUsage> {
    let stat = rustix::fs::statvfs(path).ok()?;
    let block_size = if stat.f_frsize > 0 {
        stat.f_frsize
    } else {
        stat.f_bsize
    };
    let total = stat.f_blocks.saturating_mul(block_size);
    let free = stat.f_bfree.saturating_mul(block_size);
    let available = stat.f_bavail.saturating_mul(block_size);
    let used = total.saturating_sub(free);
    let used_percent = if total > 0 {
        ((used as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0) as u32
    } else {
        0
    };
    Some(FilesystemUsage {
        total_bytes: total,
        used_bytes: used,
        available_bytes: available,
        used_percent,
    })
}

pub fn decode_null_terminated(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

#[derive(Clone, Debug, PartialEq)]
pub struct StorageRow {
    pub key: String,
    pub path: String,
    pub device: String,
    pub label: String,
    pub uuid: String,
    pub fs_type: String,
    pub drive_path: String,
    pub drive_model: String,
    pub drive_vendor: String,
    pub connection_bus: String,
    pub removable: bool,
    pub mounted: bool,
    pub mount_point: String,
    pub size_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub used_percent: u32,
    pub can_eject: bool,
}

impl StorageRow {
    pub fn to_value(&self) -> Value {
        Value::object([
            ("key", Value::from(self.key.clone())),
            ("path", Value::from(self.path.clone())),
            ("device", Value::from(self.device.clone())),
            ("label", Value::from(self.label.clone())),
            ("uuid", Value::from(self.uuid.clone())),
            ("fsType", Value::from(self.fs_type.clone())),
            ("drivePath", Value::from(self.drive_path.clone())),
            ("driveModel", Value::from(self.drive_model.clone())),
            ("driveVendor", Value::from(self.drive_vendor.clone())),
            ("connectionBus", Value::from(self.connection_bus.clone())),
            ("removable", Value::Bool(self.removable)),
            ("mounted", Value::Bool(self.mounted)),
            ("mountPoint", Value::from(self.mount_point.clone())),
            ("sizeBytes", Value::from(self.size_bytes)),
            ("usedBytes", Value::from(self.used_bytes)),
            ("availableBytes", Value::from(self.available_bytes)),
            ("usedPercent", Value::from(self.used_percent)),
            ("canEject", Value::Bool(self.can_eject)),
        ])
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StorageSnapshot {
    pub available: bool,
    pub busy: bool,
    pub last_error: String,
    pub rows: Vec<StorageRow>,
}

impl StorageSnapshot {
    pub fn unavailable() -> Self {
        Self::default()
    }

    pub fn drive_count(&self) -> u64 {
        let mut drives = std::collections::HashSet::new();
        for row in &self.rows {
            drives.insert(row.drive_path.as_str());
        }
        drives.len() as u64
    }

    pub fn mounted_count(&self) -> u64 {
        self.rows.iter().filter(|row| row.mounted).count() as u64
    }

    pub fn scalar_fields(&self) -> Value {
        Value::object([
            ("available", Value::Bool(self.available)),
            ("driveCount", Value::from(self.drive_count())),
            ("mountedCount", Value::from(self.mounted_count())),
            ("busy", Value::Bool(self.busy)),
            ("lastError", Value::from(self.last_error.clone())),
        ])
    }

    pub fn to_value(&self) -> Value {
        let mut entries = self.scalar_fields();
        if let Value::Map(map) = &mut entries {
            map.push((
                Value::Text("rows".to_owned()),
                Value::Array(self.rows.iter().map(StorageRow::to_value).collect()),
            ));
        }
        entries
    }
}

fn prop_object_path(props: &DbusProps, key: &str) -> Option<String> {
    props
        .get(key)
        .and_then(|value| zbus::zvariant::OwnedObjectPath::try_from(value.try_clone().ok()?).ok())
        .map(|path| path.to_string())
}

fn prop_byte_arrays(props: &DbusProps, key: &str) -> Vec<Vec<u8>> {
    props
        .get(key)
        .and_then(|value| value.try_clone().ok())
        .and_then(|value| Vec::<Vec<u8>>::try_from(value).ok())
        .unwrap_or_default()
}

fn drive_props<'a>(objects: &'a ManagedObjects, drive_path: &str) -> Option<&'a DbusProps> {
    objects
        .iter()
        .find(|(path, _)| path.as_str() == drive_path)
        .and_then(|(_, interfaces)| interfaces.get(DRIVE_IFACE))
}

/// 从 UDisks2 managed objects 过滤可移动/USB 驱动器下的 Filesystem 分区。
pub fn parse_rows(objects: &ManagedObjects) -> Vec<StorageRow> {
    let mut rows = Vec::new();
    for (object_path, interfaces) in objects {
        let Some(filesystem) = interfaces.get(FILESYSTEM_IFACE) else {
            continue;
        };
        let Some(block) = interfaces.get(BLOCK_IFACE) else {
            continue;
        };
        let Some(drive_path) = prop_object_path(block, "Drive") else {
            continue;
        };
        let Some(drive) = drive_props(objects, &drive_path) else {
            continue;
        };
        let removable = prop_bool(drive, "Removable").unwrap_or(false);
        let connection_bus = prop_string(drive, "ConnectionBus").unwrap_or_default();
        let is_usb = connection_bus.eq_ignore_ascii_case("usb");
        if !removable && !is_usb {
            continue;
        }
        let mount_points: Vec<String> = prop_byte_arrays(filesystem, "MountPoints")
            .into_iter()
            .map(|bytes| decode_null_terminated(&bytes))
            .filter(|point| !point.is_empty())
            .collect();
        let mount_point = mount_points.first().cloned().unwrap_or_default();
        let mounted = !mount_point.is_empty();
        let device = prop_bytes(block, "Device")
            .map(|bytes| decode_null_terminated(&bytes))
            .unwrap_or_default();
        let preferred = prop_bytes(block, "PreferredDevice")
            .map(|bytes| decode_null_terminated(&bytes))
            .unwrap_or_default();
        let path = if preferred.is_empty() {
            device.clone()
        } else {
            preferred
        };
        let can_eject = prop_bool(drive, "CanPowerOff").unwrap_or(false)
            || prop_bool(drive, "Ejectable").unwrap_or(false);
        let mut row = StorageRow {
            key: object_path.to_string(),
            path,
            device,
            label: prop_string(block, "IdLabel").unwrap_or_default(),
            uuid: prop_string(block, "IdUuid").unwrap_or_default(),
            fs_type: prop_string(block, "IdType").unwrap_or_default(),
            drive_path,
            drive_model: prop_string(drive, "Model").unwrap_or_default(),
            drive_vendor: prop_string(drive, "Vendor").unwrap_or_default(),
            connection_bus,
            removable,
            mounted,
            mount_point,
            size_bytes: prop_u64(block, "Size").unwrap_or(0),
            used_bytes: 0,
            available_bytes: 0,
            used_percent: 0,
            can_eject,
        };
        if mounted {
            if let Some(usage) = statvfs_usage(Path::new(&row.mount_point)) {
                if usage.total_bytes > 0 {
                    row.size_bytes = usage.total_bytes;
                }
                row.used_bytes = usage.used_bytes;
                row.available_bytes = usage.available_bytes;
                row.used_percent = usage.used_percent;
            }
        }
        rows.push(row);
    }
    rows.sort_by(|a, b| {
        a.device
            .cmp(&b.device)
            .then_with(|| a.key.cmp(&b.key))
    });
    rows
}

fn find_row<'a>(rows: &'a [StorageRow], key: &str) -> Option<&'a StorageRow> {
    rows.iter().find(|row| row.key == key)
}

/// 计算把 prev 行列表增量更新为 next 所需的 ListOp 序列。
pub fn diff_rows(prev: &[StorageRow], next: &[StorageRow]) -> Vec<ListOp> {
    let mut ops = Vec::new();
    let mut current: Vec<String> = prev.iter().map(|row| row.key.clone()).collect();
    let next_keys: std::collections::HashSet<&str> =
        next.iter().map(|row| row.key.as_str()).collect();

    for row in prev {
        if !next_keys.contains(row.key.as_str()) {
            if let Some(index) = current.iter().position(|key| key == &row.key) {
                current.remove(index);
            }
            ops.push(ListOp::Remove {
                key: row.key.clone(),
            });
        }
    }

    for (index, row) in next.iter().enumerate() {
        let previous = find_row(prev, &row.key);
        match current.iter().position(|key| key == &row.key) {
            None => {
                let at = index.min(current.len());
                current.insert(at, row.key.clone());
                ops.push(ListOp::Upsert {
                    key: row.key.clone(),
                    index: Some(index as u64),
                    row: row.to_value(),
                });
            }
            Some(position) => {
                if previous != Some(row) {
                    ops.push(ListOp::Upsert {
                        key: row.key.clone(),
                        index: None,
                        row: row.to_value(),
                    });
                }
                if position != index {
                    current.remove(position);
                    let at = index.min(current.len());
                    current.insert(at, row.key.clone());
                    ops.push(ListOp::Move {
                        key: row.key.clone(),
                        index: index as u64,
                    });
                }
            }
        }
    }
    ops
}

struct StoragePublisher {
    hub: SharedHub,
    rev: u64,
    last: Option<StorageSnapshot>,
}

impl StoragePublisher {
    fn new(hub: SharedHub) -> Self {
        Self {
            hub,
            rev: 0,
            last: None,
        }
    }

    fn publish(&mut self, next: &StorageSnapshot) {
        match &self.last {
            None => {
                self.rev += 1;
                self.hub
                    .publish_snapshot(TOPIC_STORAGE, self.rev, next.to_value());
            }
            Some(prev) => {
                let scalar_diff = changed_fields(&prev.scalar_fields(), &next.scalar_fields());
                if !matches!(&scalar_diff, Value::Map(entries) if entries.is_empty()) {
                    self.rev += 1;
                    let _ = self.hub.publish_patch(TOPIC_STORAGE, self.rev, scalar_diff);
                }
                let ops = diff_rows(&prev.rows, &next.rows);
                if !ops.is_empty() {
                    self.rev += 1;
                    let _ = self.hub.publish_list_delta(TOPIC_STORAGE, self.rev, ops);
                }
            }
        }
        self.last = Some(next.clone());
    }
}

struct StorageInner {
    objects: ManagedObjects,
    snapshot: StorageSnapshot,
    publisher: StoragePublisher,
}

struct StorageService {
    bus_addr: Option<String>,
    inner: Mutex<StorageInner>,
    busy: AtomicBool,
}

impl StorageService {
    fn publish_snapshot(&self, available: bool, objects: ManagedObjects, last_error: Option<String>) {
        let rows = parse_rows(&objects);
        let mut inner = self.inner.lock().expect("storage lock poisoned");
        let snapshot = StorageSnapshot {
            available,
            busy: self.busy.load(Ordering::SeqCst),
            last_error: last_error.unwrap_or_else(|| inner.snapshot.last_error.clone()),
            rows,
        };
        inner.objects = objects;
        inner.snapshot = snapshot.clone();
        inner.publisher.publish(&snapshot);
    }

    fn begin_op(&self) -> Result<(), String> {
        if self
            .busy
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err("storage operation already in progress".to_owned());
        }
        let mut inner = self.inner.lock().expect("storage lock poisoned");
        inner.snapshot.busy = true;
        let snapshot = inner.snapshot.clone();
        inner.publisher.publish(&snapshot);
        Ok(())
    }

    fn finish_op(&self, error: Option<String>) {
        let mut inner = self.inner.lock().expect("storage lock poisoned");
        inner.snapshot.busy = false;
        inner.snapshot.last_error = error.unwrap_or_default();
        self.busy.store(false, Ordering::SeqCst);
        let snapshot = inner.snapshot.clone();
        inner.publisher.publish(&snapshot);
    }

    fn current_value(&self) -> Value {
        let inner = self.inner.lock().expect("storage lock poisoned");
        inner.snapshot.to_value()
    }

    fn resolve_object_path(&self, target: &str) -> Result<String, String> {
        let inner = self.inner.lock().expect("storage lock poisoned");
        if let Some(row) = inner
            .snapshot
            .rows
            .iter()
            .find(|row| row.key == target || row.path == target || row.device == target)
        {
            return Ok(row.key.clone());
        }
        if target.starts_with("/org/freedesktop/UDisks2/block_devices/") {
            return Ok(target.to_owned());
        }
        Err(format!("unknown device: {target}"))
    }

    fn resolve_eject_target(&self, target: &str) -> Result<(String, Vec<StorageRow>), String> {
        let inner = self.inner.lock().expect("storage lock poisoned");
        let drive_path = if let Some(row) = inner
            .snapshot
            .rows
            .iter()
            .find(|row| row.key == target || row.path == target || row.device == target)
        {
            row.drive_path.clone()
        } else if let Some(row) = inner
            .snapshot
            .rows
            .iter()
            .find(|row| row.drive_path == target)
        {
            row.drive_path.clone()
        } else if target.starts_with("/org/freedesktop/UDisks2/drives/") {
            target.to_owned()
        } else {
            return Err(format!("unknown device: {target}"));
        };
        let mounted = inner
            .snapshot
            .rows
            .iter()
            .filter(|row| row.drive_path == drive_path && row.mounted)
            .cloned()
            .collect();
        Ok((drive_path, mounted))
    }

    fn fetch_managed(&self, conn: &zbus::blocking::Connection) -> Result<ManagedObjects, String> {
        if !name_has_owner_blocking(conn, UDISKS_SERVICE) {
            return Err("UDisks2 unavailable".to_owned());
        }
        let message = conn
            .call_method(
                Some(UDISKS_SERVICE),
                UDISKS_PATH,
                Some(OBJECT_MANAGER_IFACE),
                "GetManagedObjects",
                &(),
            )
            .map_err(|err| err.to_string())?;
        message
            .body()
            .deserialize::<ManagedObjects>()
            .map_err(|err| err.to_string())
    }

    fn empty_options() -> HashMap<String, zbus::zvariant::OwnedValue> {
        HashMap::new()
    }

    fn call_fs_method(
        conn: &zbus::blocking::Connection,
        object_path: &str,
        method: &str,
    ) -> Result<String, String> {
        let options = Self::empty_options();
        let message = conn
            .call_method(
                Some(UDISKS_SERVICE),
                object_path,
                Some(FILESYSTEM_IFACE),
                method,
                &(options,),
            )
            .map_err(|err| err.to_string())?;
        if method == "Mount" {
            message
                .body()
                .deserialize::<String>()
                .map_err(|err| err.to_string())
        } else {
            Ok(String::new())
        }
    }

    fn do_mount(&self, target: &str) -> Result<Value, String> {
        let object_path = self.resolve_object_path(target)?;
        let conn = connect_system_blocking(self.bus_addr.as_deref())?;
        let mount_point = Self::call_fs_method(&conn, &object_path, "Mount")?;
        let objects = self.fetch_managed(&conn)?;
        self.publish_snapshot(true, objects, Some(String::new()));
        Ok(Value::object([
            ("path", Value::from(target.to_owned())),
            ("objectPath", Value::from(object_path)),
            ("mounted", Value::Bool(true)),
            ("mountPoint", Value::from(mount_point)),
        ]))
    }

    fn do_unmount(&self, target: &str) -> Result<Value, String> {
        let object_path = self.resolve_object_path(target)?;
        let conn = connect_system_blocking(self.bus_addr.as_deref())?;
        Self::call_fs_method(&conn, &object_path, "Unmount")?;
        let objects = self.fetch_managed(&conn)?;
        self.publish_snapshot(true, objects, Some(String::new()));
        Ok(Value::object([
            ("path", Value::from(target.to_owned())),
            ("objectPath", Value::from(object_path)),
            ("mounted", Value::Bool(false)),
        ]))
    }

    fn do_eject(&self, target: &str) -> Result<Value, String> {
        let (drive_path, mounted_rows) = self.resolve_eject_target(target)?;
        let conn = connect_system_blocking(self.bus_addr.as_deref())?;
        let mut first_error = None;
        for row in &mounted_rows {
            if let Err(err) = Self::call_fs_method(&conn, &row.key, "Unmount") {
                if first_error.is_none() {
                    first_error = Some(err);
                }
            }
        }
        if let Some(err) = first_error {
            return Err(err);
        }
        let options = Self::empty_options();
        conn.call_method(
            Some(UDISKS_SERVICE),
            drive_path.as_str(),
            Some(DRIVE_IFACE),
            "PowerOff",
            &(options,),
        )
        .map_err(|err| err.to_string())?;
        let objects = self.fetch_managed(&conn)?;
        self.publish_snapshot(true, objects, Some(String::new()));
        Ok(Value::object([
            ("path", Value::from(target.to_owned())),
            ("drivePath", Value::from(drive_path)),
            ("ejected", Value::Bool(true)),
        ]))
    }

    fn do_refresh(&self) -> Result<(), String> {
        let conn = connect_system_blocking(self.bus_addr.as_deref())?;
        let objects = self.fetch_managed(&conn)?;
        self.publish_snapshot(true, objects, Some(String::new()));
        Ok(())
    }

    fn refresh(&self) -> Result<Value, String> {
        self.begin_op()?;
        match self.do_refresh() {
            Ok(()) => {
                self.finish_op(None);
                Ok(self.current_value())
            }
            Err(err) => {
                self.finish_op(Some(err.clone()));
                Err(err)
            }
        }
    }

    fn run_op<F>(&self, operation: F) -> Result<Value, String>
    where
        F: FnOnce(&Self) -> Result<Value, String>,
    {
        self.begin_op()?;
        let result = operation(self);
        match result {
            Ok(value) => {
                self.finish_op(None);
                Ok(value)
            }
            Err(err) => {
                self.finish_op(Some(err.clone()));
                Err(err)
            }
        }
    }
}

fn apply_interfaces_added(
    objects: &mut ManagedObjects,
    path: zbus::zvariant::OwnedObjectPath,
    interfaces: HashMap<String, DbusProps>,
) {
    let entry = objects.entry(path).or_default();
    for (interface, props) in interfaces {
        entry.insert(interface, props);
    }
}

fn apply_interfaces_removed(
    objects: &mut ManagedObjects,
    path: &zbus::zvariant::OwnedObjectPath,
    interfaces: &[String],
) {
    if let Some(entry) = objects.get_mut(path) {
        for interface in interfaces {
            entry.remove(interface);
        }
        if entry.is_empty() {
            objects.remove(path);
        }
    }
}

async fn fetch_managed_async(conn: &zbus::Connection) -> Result<ManagedObjects, String> {
    let message = conn
        .call_method(
            Some(UDISKS_SERVICE),
            UDISKS_PATH,
            Some(OBJECT_MANAGER_IFACE),
            "GetManagedObjects",
            &(),
        )
        .await
        .map_err(|err| err.to_string())?;
    message
        .body()
        .deserialize::<ManagedObjects>()
        .map_err(|err| err.to_string())
}

async fn run_storage(
    service: Arc<StorageService>,
    options: HardwareOptions,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let Ok(conn) = connect_system_async(options.system_bus.as_deref()).await else {
        return;
    };
    if !name_has_owner_async(&conn, UDISKS_SERVICE).await {
        return;
    }
    let Ok(mut objects) = fetch_managed_async(&conn).await else {
        return;
    };
    service.publish_snapshot(true, objects.clone(), Some(String::new()));

    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(UDISKS_SERVICE)
        .map(|builder| builder.build());
    let Ok(rule) = rule else {
        return;
    };
    let Ok(stream) = zbus::MessageStream::for_match_rule(rule, &conn, None).await else {
        return;
    };
    let mut stream = Box::pin(stream);
    loop {
        let next = tokio::select! {
            _ = wait_shutdown(&mut shutdown) => break,
            item = next_stream(&mut stream) => item,
        };
        let Some(Ok(message)) = next else {
            break;
        };
        let (interface, member, path) = {
            let header = message.header();
            (
                header.interface().map(|v| v.to_string()).unwrap_or_default(),
                header.member().map(|v| v.to_string()).unwrap_or_default(),
                header.path().map(|v| v.to_string()).unwrap_or_default(),
            )
        };
        let mut changed = false;
        if interface == OBJECT_MANAGER_IFACE || interface == "org.freedesktop.DBus.ObjectManager" {
            match member.as_str() {
                "InterfacesAdded" => {
                    if let Ok((path, interfaces)) = message
                        .body()
                        .deserialize::<(zbus::zvariant::OwnedObjectPath, HashMap<String, DbusProps>)>()
                    {
                        apply_interfaces_added(&mut objects, path, interfaces);
                        changed = true;
                    }
                }
                "InterfacesRemoved" => {
                    if let Ok((path, interfaces)) = message
                        .body()
                        .deserialize::<(zbus::zvariant::OwnedObjectPath, Vec<String>)>()
                    {
                        apply_interfaces_removed(&mut objects, &path, &interfaces);
                        changed = true;
                    }
                }
                _ => {}
            }
        } else if interface == "org.freedesktop.DBus.Properties"
            && member == "PropertiesChanged"
        {
            if let Ok((changed_iface, changed_props, invalidated)) = message
                .body()
                .deserialize::<(String, DbusProps, Vec<String>)>()
            {
                if !changed_props.is_empty() {
                    if let Ok(owned_path) = zbus::zvariant::OwnedObjectPath::try_from(path.as_str()) {
                        if let Some(entry) = objects.get_mut(&owned_path) {
                            if let Some(props) = entry.get_mut(&changed_iface) {
                                for (key, value) in changed_props {
                                    props.insert(key, value);
                                }
                            }
                        }
                    }
                    changed = true;
                }
                if !invalidated.is_empty() {
                    if let Ok(fresh) = fetch_managed_async(&conn).await {
                        objects = fresh;
                        changed = true;
                    }
                }
            }
        }
        if changed {
            service.publish_snapshot(true, objects.clone(), None);
        }
    }
    if !*shutdown.borrow() {
        service.publish_snapshot(false, HashMap::new(), None);
    }
}

pub fn start(
    hub: &SharedHub,
    options: &HardwareOptions,
    runtime: Option<tokio::runtime::Handle>,
    shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let mut publisher = StoragePublisher::new(hub.clone());
    let initial = StorageSnapshot::unavailable();
    publisher.publish(&initial);
    let service = Arc::new(StorageService {
        bus_addr: options.system_bus.clone(),
        inner: Mutex::new(StorageInner {
            objects: HashMap::new(),
            snapshot: initial,
            publisher,
        }),
        busy: AtomicBool::new(false),
    });

    let mount_service = service.clone();
    hub.register_rpc("storage.mount", move |call: &Call, _| {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let path = match arg_text(call, "path") {
            Ok(path) => path,
            Err(err) => return error_reply(call, err),
        };
        match mount_service.run_op(|service| service.do_mount(path)) {
            Ok(value) => ok_reply(call, value),
            Err(err) => error_reply(call, err),
        }
    });

    let unmount_service = service.clone();
    hub.register_rpc("storage.unmount", move |call: &Call, _| {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let path = match arg_text(call, "path") {
            Ok(path) => path,
            Err(err) => return error_reply(call, err),
        };
        match unmount_service.run_op(|service| service.do_unmount(path)) {
            Ok(value) => ok_reply(call, value),
            Err(err) => error_reply(call, err),
        }
    });

    let eject_service = service.clone();
    hub.register_rpc("storage.eject", move |call: &Call, _| {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        let path = match arg_text(call, "path") {
            Ok(path) => path,
            Err(err) => return error_reply(call, err),
        };
        match eject_service.run_op(|service| service.do_eject(path)) {
            Ok(value) => ok_reply(call, value),
            Err(err) => error_reply(call, err),
        }
    });

    let refresh_service = service.clone();
    hub.register_rpc("storage.refresh", move |call: &Call, _| {
        if let Err(err) = check_args(call) {
            return error_reply(call, err);
        }
        match refresh_service.refresh() {
            Ok(value) => ok_reply(call, value),
            Err(err) => error_reply(call, err),
        }
    });

    let Some(runtime) = runtime else {
        return;
    };
    let worker_options = options.clone();
    runtime.spawn(run_storage(service, worker_options, shutdown));
}
