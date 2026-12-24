//! 工作区轻量文件扫描器：忽略构建产物与隐藏目录，按根目录缓存相对路径列表。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const IGNORED: [&str; 6] = [".git", "target", "node_modules", ".venv", "dist", "build"];
const CACHE_LIMIT: usize = 20_000;
const CACHE_TTL: Duration = Duration::from_secs(15);

struct CachedScan {
    scanned_at: Instant,
    files: Vec<String>,
}

fn cache() -> &'static Mutex<HashMap<PathBuf, CachedScan>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedScan>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn ignored(name: &str, is_directory: bool) -> bool {
    IGNORED.contains(&name) || (is_directory && name.starts_with('.'))
}

fn collect(root: &Path, directory: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut paths: Vec<_> = entries.filter_map(Result::ok).collect();
    paths.sort_by_key(|entry| entry.file_name());
    for entry in paths {
        if out.len() >= CACHE_LIMIT {
            return;
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if ignored(name, file_type.is_dir()) {
            continue;
        }
        if file_type.is_dir() {
            collect(root, &path, out);
        } else if file_type.is_file() {
            if let Ok(relative) = path.strip_prefix(root) {
                out.push(relative.to_string_lossy().into_owned());
            }
        }
    }
}

/// 扫描 `root` 下的常规文件并返回相对路径（按字典序），最多返回 `max_files` 条。
/// 同一目录的完整结果会被缓存，避免实时文件引用过滤反复遍历磁盘。
pub fn scan_workspace_files(root: &Path, max_files: usize) -> Vec<String> {
    let key = root.to_path_buf();
    let now = Instant::now();
    let mut guard = match cache().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    let fresh = guard
        .get(&key)
        .is_some_and(|entry| now.duration_since(entry.scanned_at) < CACHE_TTL);
    if !fresh {
        let mut out = Vec::new();
        collect(root, root, &mut out);
        out.sort();
        guard.insert(
            key.clone(),
            CachedScan {
                scanned_at: now,
                files: out,
            },
        );
    }
    guard
        .get(&key)
        .map(|entry| entry.files.iter().take(max_files).cloned().collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::scan_workspace_files;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn scans_relative_files_and_skips_ignored_directories() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root: PathBuf = std::env::temp_dir().join(format!("dsh-glance-files-{unique}"));
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::create_dir_all(root.join(".hidden")).unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(root.join("README.md"), "# r").unwrap();
        fs::write(root.join("target/ignored.txt"), "x").unwrap();
        fs::write(root.join(".hidden/secret.txt"), "x").unwrap();
        let files = scan_workspace_files(&root, 10);
        assert_eq!(
            files,
            vec!["README.md".to_owned(), "src/main.rs".to_owned()]
        );
        assert_eq!(scan_workspace_files(&root, 1).len(), 1);
        let _ = fs::remove_dir_all(&root);
    }
}
