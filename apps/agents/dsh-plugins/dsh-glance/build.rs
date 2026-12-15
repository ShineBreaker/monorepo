//! GTK 版本自适应：GTK >= 4.24 用原生 CSS backdrop-filter；更低版本由 wayland-scanner 生成
//! ext-background-effect-v1 的客户端绑定，交给 `src/blur.rs` 经 libwayland-client 使用。
//! 桌宠窗口的输入区裁剪（wl_surface.set_input_region）与 GTK 版本无关，始终编译对应的 C shim。
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

/// 让 Rust 侧只调用带具体类型的入口：接口名、能力位与请求 opcode 全部取自 wayland-scanner
/// 生成的头文件，Rust 代码里不出现任何手写的协议数字。
const BLUR_SHIM: &str = r#"
#include <stdint.h>
#include <stdlib.h>
#include <wayland-client.h>
#include "ext-background-effect-client-protocol.h"

struct wl_registry *dsh_wl_display_get_registry(struct wl_proxy *display_wrapper) {
    return wl_display_get_registry((struct wl_display *)display_wrapper);
}
const char *dsh_wl_manager_interface_name(void) {
    return ext_background_effect_manager_v1_interface.name;
}
struct ext_background_effect_manager_v1 *dsh_wl_registry_bind_manager(struct wl_registry *registry, uint32_t name, uint32_t advertised) {
    const uint32_t supported = ext_background_effect_manager_v1_interface.version;
    return wl_registry_bind(registry, name, &ext_background_effect_manager_v1_interface, advertised < supported ? advertised : supported);
}

/* listener 结构体与回调布局完全由生成头文件决定，Rust 侧不手写 ABI 布局。 */
struct dsh_wl_registry_listener {
    struct wl_registry_listener inner;
    void *state;
    void (*on_global)(void *, struct wl_registry *, uint32_t, const char *, uint32_t);
    void (*on_global_remove)(void *, struct wl_registry *, uint32_t);
};
static void dsh_wl_registry_global(void *data, struct wl_registry *registry, uint32_t name, const char *interface, uint32_t version) {
    struct dsh_wl_registry_listener *listener = data;
    listener->on_global(listener->state, registry, name, interface, version);
}
static void dsh_wl_registry_global_remove(void *data, struct wl_registry *registry, uint32_t name) {
    struct dsh_wl_registry_listener *listener = data;
    listener->on_global_remove(listener->state, registry, name);
}
void *dsh_wl_registry_listen(struct wl_registry *registry, void *state,
        void (*on_global)(void *, struct wl_registry *, uint32_t, const char *, uint32_t),
        void (*on_global_remove)(void *, struct wl_registry *, uint32_t)) {
    struct dsh_wl_registry_listener *listener = calloc(1, sizeof *listener);
    if (!listener) return NULL;
    listener->inner.global = dsh_wl_registry_global;
    listener->inner.global_remove = dsh_wl_registry_global_remove;
    listener->state = state;
    listener->on_global = on_global;
    listener->on_global_remove = on_global_remove;
    if (wl_registry_add_listener(registry, &listener->inner, listener) < 0) {
        free(listener);
        return NULL;
    }
    return listener;
}
void dsh_wl_registry_listener_destroy(void *raw) {
    free(raw);
}

struct dsh_wl_manager_listener {
    struct ext_background_effect_manager_v1_listener inner;
    void *state;
    void (*on_capabilities)(void *, struct ext_background_effect_manager_v1 *, uint32_t);
};
static void dsh_wl_manager_capabilities(void *data, struct ext_background_effect_manager_v1 *manager, uint32_t flags) {
    struct dsh_wl_manager_listener *listener = data;
    listener->on_capabilities(listener->state, manager, flags);
}
void *dsh_wl_manager_listen(struct ext_background_effect_manager_v1 *manager, void *state,
        void (*on_capabilities)(void *, struct ext_background_effect_manager_v1 *, uint32_t)) {
    struct dsh_wl_manager_listener *listener = calloc(1, sizeof *listener);
    if (!listener) return NULL;
    listener->inner.capabilities = dsh_wl_manager_capabilities;
    listener->state = state;
    listener->on_capabilities = on_capabilities;
    if (ext_background_effect_manager_v1_add_listener(manager, &listener->inner, listener) < 0) {
        free(listener);
        return NULL;
    }
    return listener;
}
void dsh_wl_manager_listener_destroy(void *raw) {
    free(raw);
}

int dsh_wl_capabilities_have_blur(uint32_t flags) {
    return (flags & EXT_BACKGROUND_EFFECT_MANAGER_V1_CAPABILITY_BLUR) != 0;
}
void dsh_wl_manager_destroy(struct ext_background_effect_manager_v1 *manager) {
    ext_background_effect_manager_v1_destroy(manager);
}
struct ext_background_effect_surface_v1 *dsh_wl_manager_get_effect(struct ext_background_effect_manager_v1 *manager, struct wl_surface *surface) {
    return ext_background_effect_manager_v1_get_background_effect(manager, surface);
}
void dsh_wl_effect_destroy(struct ext_background_effect_surface_v1 *effect) {
    ext_background_effect_surface_v1_destroy(effect);
}
void dsh_wl_effect_set_blur_region(struct ext_background_effect_surface_v1 *effect, struct wl_region *region) {
    ext_background_effect_surface_v1_set_blur_region(effect, region);
}
struct wl_region *dsh_wl_compositor_create_region(struct wl_compositor *compositor) {
    return wl_compositor_create_region(compositor);
}
void dsh_wl_region_add(struct wl_region *region, int32_t x, int32_t y, int32_t width, int32_t height) {
    wl_region_add(region, x, y, width, height);
}
void dsh_wl_region_destroy(struct wl_region *region) {
    wl_region_destroy(region);
}
"#;

/// 桌宠窗口的输入区：只把命中框与可点击气泡矩形交给合成器，透明区域不吃点击。
/// 与模糊 shim 一样经 C 侧调用 libwayland-client，Rust 侧不手写 opcode。
const INPUT_REGION_SHIM: &str = r#"
#include <stdint.h>
#include <wayland-client.h>

struct dsh_wl_input_box {
    int32_t x;
    int32_t y;
    int32_t width;
    int32_t height;
};

int dsh_wl_surface_set_input_region_boxes(struct wl_surface *surface, struct wl_compositor *compositor, const struct dsh_wl_input_box *boxes, uint32_t count) {
    struct wl_region *region = wl_compositor_create_region(compositor);
    if (!region) return 0;
    for (uint32_t i = 0; i < count; i++) {
        if (boxes[i].width > 0 && boxes[i].height > 0) {
            wl_region_add(region, boxes[i].x, boxes[i].y, boxes[i].width, boxes[i].height);
        }
    }
    wl_surface_set_input_region(surface, region);
    wl_region_destroy(region);
    return 1;
}
"#;

fn main() {
    println!("cargo:rustc-check-cfg=cfg(gtk_blur_css)");
    for variable in [
        "PKG_CONFIG_PATH",
        "PKG_CONFIG_LIBDIR",
        "PKG_CONFIG_SYSROOT_DIR",
    ] {
        println!("cargo:rerun-if-env-changed={variable}");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let wayland_include = path_from_pkg_config("--variable=includedir", "wayland-client");

    // 输入区 shim 始终编译：GTK >= 4.24 不编模糊方案，但桌宠窗口的输入区仍要用。
    let input_shim = out.join("input-region-shim.c");
    std::fs::write(&input_shim, INPUT_REGION_SHIM).expect("write the input region C shim");
    let mut input_build = cc::Build::new();
    input_build.file(&input_shim).include(&wayland_include);
    input_build.compile("dsh_wayland_input_region");

    if gtk_minor_version() >= 24 {
        println!("cargo:rustc-cfg=gtk_blur_css");
        emit_wayland_link_flags();
        return;
    }
    if env::var_os("CARGO_FEATURE_BLUR_FALLBACK").is_some() {
        let xml = path_from_pkg_config("--variable=pkgdatadir", "wayland-protocols")
            .join("staging/ext-background-effect/ext-background-effect-v1.xml");
        println!("cargo:rerun-if-changed={}", xml.display());
        let header = out.join("ext-background-effect-client-protocol.h");
        let source = out.join("ext-background-effect-protocol.c");
        let shim = out.join("blur-shim.c");
        scan("client-header", &xml, &header);
        scan("private-code", &xml, &source);
        std::fs::write(&shim, BLUR_SHIM).expect("write the typed Wayland C shim");

        let mut build = cc::Build::new();
        build
            .file(source)
            .file(shim)
            .include(&out)
            .include(&wayland_include);
        build.compile("ext_background_effect");
    }
    emit_wayland_link_flags();
}

/// libgtk4-layer-shell 靠替换 libwayland-client 的入口符号工作，链接时必须排在它前面。
fn emit_wayland_link_flags() {
    for directory in link_directories("gtk4-layer-shell-0") {
        println!("cargo:rustc-link-search=native={directory}");
    }
    println!("cargo:rustc-link-lib=dylib=gtk4-layer-shell");
    for directory in link_directories("wayland-client") {
        println!("cargo:rustc-link-search=native={directory}");
    }
    println!("cargo:rustc-link-lib=dylib=wayland-client");
}

/// 已安装 GTK 的次版本号。
fn gtk_minor_version() -> u32 {
    let version = pkg_config("--modversion", "gtk4");
    version
        .trim()
        .split('.')
        .nth(1)
        .and_then(|minor| minor.parse().ok())
        .unwrap_or_else(|| panic!("gtk4 报告了无法解析的版本：{version}"))
}

/// 包在链接器搜索路径中的目录。
fn link_directories(package: &str) -> Vec<String> {
    pkg_config("--libs-only-L", package)
        .split_whitespace()
        .filter_map(|flag| flag.strip_prefix("-L").map(str::to_owned))
        .collect()
}

/// pkg-config 返回的路径；环境偶尔给出 `//gnu/store` 这类双斜杠前缀，这里折叠掉。
fn path_from_pkg_config(argument: &str, package: &str) -> PathBuf {
    let raw = pkg_config(argument, package);
    PathBuf::from(raw.trim()).components().collect()
}

fn pkg_config(argument: &str, package: &str) -> String {
    let output = Command::new("pkg-config")
        .args([argument, package])
        .output()
        .unwrap_or_else(|error| panic!("无法运行 pkg-config：{error}"));
    assert!(
        output.status.success(),
        "pkg-config {argument} {package} 失败：{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    String::from_utf8(output.stdout).expect("pkg-config 输出是 UTF-8")
}

fn scan(mode: &str, xml: &Path, output: &Path) {
    let status = Command::new("wayland-scanner")
        .arg(mode)
        .arg(xml)
        .arg(output)
        .status()
        .unwrap_or_else(|error| panic!("无法运行 wayland-scanner：{error}"));
    assert!(status.success(), "wayland-scanner {mode} 失败");
}
