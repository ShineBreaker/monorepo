//! 工作区轻量文件扫描器：忽略构建产物与隐藏目录，按根目录缓存相对路径列表。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const IGNORED: [&str; 6] = [".git", "target", "node_modules", ".venv", "dist", "build"];
const CACHE_LIMIT: usize = 20_000;
const MAX_CACHED_ROOTS: usize = 8;
const CACHE_TTL: Duration = Duration::from_secs(15);

struct CachedScan {
    scanned_at: Instant,
    files: Arc<[String]>,
}

type CacheKey = (PathBuf, usize);

fn cache() -> &'static Mutex<HashMap<CacheKey, CachedScan>> {
    static CACHE: OnceLock<Mutex<HashMap<CacheKey, CachedScan>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn ignored(name: &str, is_directory: bool) -> bool {
    IGNORED.contains(&name) || (is_directory && name.starts_with('.'))
}

fn sensitive_file(name: &str) -> bool {
    name == ".netrc" || name.starts_with(".env") || name == ".git-credentials"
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
        if file_type.is_file() && sensitive_file(name) {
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
/// 同一目录与上限的结果会被缓存为 `Arc<[String]>`，零拷贝共享，避免反复遍历磁盘与复制整表。
pub fn scan_workspace_files(root: &Path, max_files: usize) -> Arc<[String]> {
    let limit = max_files.min(CACHE_LIMIT);
    let key = (root.to_path_buf(), limit);
    let now = Instant::now();
    let cached = {
        let guard = match cache().lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        guard
            .get(&key)
            .filter(|entry| now.duration_since(entry.scanned_at) < CACHE_TTL)
            .map(|entry| Arc::clone(&entry.files))
    };
    if let Some(files) = cached {
        return files;
    }
    let mut out = Vec::new();
    collect(root, root, &mut out);
    out.sort();
    out.truncate(limit);
    let files: Arc<[String]> = Arc::from(out);
    let mut guard = match cache().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    if guard.len() >= MAX_CACHED_ROOTS && !guard.contains_key(&key) {
        if let Some(oldest) = guard
            .iter()
            .min_by_key(|(_, entry)| entry.scanned_at)
            .map(|(path, _)| path.clone())
        {
            guard.remove(&oldest);
        }
    }
    guard.insert(
        key,
        CachedScan {
            scanned_at: now,
            files: Arc::clone(&files),
        },
    );
    files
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
        fs::write(root.join(".env.local"), "SECRET=1").unwrap();
        fs::write(root.join(".netrc"), "machine example").unwrap();
        fs::write(root.join("target/ignored.txt"), "x").unwrap();
        fs::write(root.join(".hidden/secret.txt"), "x").unwrap();
        let files = scan_workspace_files(&root, 10);
        assert_eq!(
            files.as_ref(),
            ["README.md".to_owned(), "src/main.rs".to_owned()]
        );
        assert_eq!(scan_workspace_files(&root, 1).len(), 1);
        let _ = fs::remove_dir_all(&root);
    }
}
