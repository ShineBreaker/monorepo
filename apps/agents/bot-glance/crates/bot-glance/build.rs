//! 编译两段极小 C shim：
//! 1. `vpx_shim.c`：调用系统 `libvpx` 单线程直解 VP9 彩色帧与 Alpha 帧，一步输出预乘 ARGB8888；
//! 2. `pangocairo_shim.c`：把 `cairo_t*` 桥接到 `PangoLayout*`，供原生 Wayland 气泡排版。
//!
//! 两者都直接包含上游 C 头文件，ABI 与常量完全由编译器校验，Rust 侧不手写结构体布局。

use std::env;
use std::path::PathBuf;
use std::process::Command;

const VPX_SHIM: &str = r#"
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <vpx/vpx_decoder.h>
#include <vpx/vp8dx.h>

struct bg_vpx_decoder {
    vpx_codec_ctx_t color;
    vpx_codec_ctx_t alpha;
    int color_ok;
    int alpha_ok;
};

static inline uint8_t clamp_u8(int v) {
    if (v < 0) return 0;
    if (v > 255) return 255;
    return (uint8_t)v;
}

struct bg_vpx_decoder *bg_vpx_new(unsigned int threads) {
    struct bg_vpx_decoder *dec = calloc(1, sizeof *dec);
    if (!dec) return NULL;
    vpx_codec_dec_cfg_t cfg;
    memset(&cfg, 0, sizeof cfg);
    cfg.threads = threads > 0 ? threads : 1;
    if (vpx_codec_dec_init(&dec->color, vpx_codec_vp9_dx(), &cfg, 0) != VPX_CODEC_OK) {
        free(dec);
        return NULL;
    }
    dec->color_ok = 1;
    if (vpx_codec_dec_init(&dec->alpha, vpx_codec_vp9_dx(), &cfg, 0) != VPX_CODEC_OK) {
        vpx_codec_destroy(&dec->color);
        free(dec);
        return NULL;
    }
    dec->alpha_ok = 1;
    return dec;
}

void bg_vpx_free(struct bg_vpx_decoder *dec) {
    if (!dec) return;
    if (dec->alpha_ok) vpx_codec_destroy(&dec->alpha);
    if (dec->color_ok) vpx_codec_destroy(&dec->color);
    free(dec);
}

/* 解码一帧 VP9 彩色 + 可选 VP9 Alpha 到预乘 ARGB8888（小端字节序 BGRA，直接匹配 Cairo ARgb32 与 Wayland WL_SHM_FORMAT_ARGB8888）。
 * alpha < 8 的残影直接清零（与 dsh-pet 契约一致）。
 * 返回 1 表示产出帧，0 表示缓冲帧（未输出），-1 表示解码错误。
 */
int bg_vpx_decode_argb(
    struct bg_vpx_decoder *dec,
    const uint8_t *color_data,
    size_t color_len,
    const uint8_t *alpha_data,
    size_t alpha_len,
    uint8_t *out_argb,
    size_t out_cap,
    uint32_t *out_w,
    uint32_t *out_h
) {
    if (!dec || !color_data || color_len == 0 || !out_argb || !out_w || !out_h) {
        return -1;
    }
    if (vpx_codec_decode(&dec->color, color_data, (unsigned int)color_len, NULL, 0) != VPX_CODEC_OK) {
        return -1;
    }
    vpx_codec_iter_t iter = NULL;
    vpx_image_t *img = vpx_codec_get_frame(&dec->color, &iter);
    if (!img) {
        return 0;
    }
    if (img->fmt != VPX_IMG_FMT_I420 && img->fmt != VPX_IMG_FMT_I42016) {
        return -1;
    }
    uint32_t w = img->d_w;
    uint32_t h = img->d_h;
    size_t need = (size_t)w * (size_t)h * 4;
    if (need > out_cap) {
        return -1;
    }

    vpx_image_t *aimg = NULL;
    if (alpha_data && alpha_len > 0) {
        if (vpx_codec_decode(&dec->alpha, alpha_data, (unsigned int)alpha_len, NULL, 0) == VPX_CODEC_OK) {
            vpx_codec_iter_t aiter = NULL;
            aimg = vpx_codec_get_frame(&dec->alpha, &aiter);
            if (aimg && (aimg->d_w != w || aimg->d_h != h)) {
                aimg = NULL;
            }
        }
    }

    const uint8_t *y_plane = img->planes[VPX_PLANE_Y];
    const uint8_t *u_plane = img->planes[VPX_PLANE_U];
    const uint8_t *v_plane = img->planes[VPX_PLANE_V];
    int y_stride = img->stride[VPX_PLANE_Y];
    int u_stride = img->stride[VPX_PLANE_U];
    int v_stride = img->stride[VPX_PLANE_V];
    const uint8_t *a_plane = aimg ? aimg->planes[VPX_PLANE_Y] : NULL;
    int a_stride = aimg ? aimg->stride[VPX_PLANE_Y] : 0;

    int bt709 = (img->cs == VPX_CS_BT_709);
    int full_range = (img->range == VPX_CR_FULL_RANGE);

    uint32_t *dst = (uint32_t *)out_argb;
    for (uint32_t y = 0; y < h; y++) {
        const uint8_t *yr = y_plane + (size_t)y * (size_t)y_stride;
        const uint8_t *ur = u_plane + (size_t)(y >> 1) * (size_t)u_stride;
        const uint8_t *vr = v_plane + (size_t)(y >> 1) * (size_t)v_stride;
        const uint8_t *ar = a_plane ? (a_plane + (size_t)y * (size_t)a_stride) : NULL;
        uint32_t *dr = dst + (size_t)y * (size_t)w;

        for (uint32_t x = 0; x < w; x++) {
            uint8_t a = ar ? ar[x] : 255;
            if (a < 8) {
                dr[x] = 0;
                continue;
            }
            int yy = (int)yr[x];
            int uu = (int)ur[x >> 1] - 128;
            int vv = (int)vr[x >> 1] - 128;

            int r, g, b;
            if (full_range) {
                int c = yy << 8;
                if (bt709) {
                    r = (c + 403 * vv + 128) >> 8;
                    g = (c - 48 * uu - 120 * vv + 128) >> 8;
                    b = (c + 475 * uu + 128) >> 8;
                } else {
                    r = (c + 359 * vv + 128) >> 8;
                    g = (c - 88 * uu - 183 * vv + 128) >> 8;
                    b = (c + 454 * uu + 128) >> 8;
                }
            } else {
                int c = (yy - 16) * 298;
                if (bt709) {
                    r = (c + 459 * vv + 128) >> 8;
                    g = (c - 55 * uu - 136 * vv + 128) >> 8;
                    b = (c + 541 * uu + 128) >> 8;
                } else {
                    r = (c + 409 * vv + 128) >> 8;
                    g = (c - 100 * uu - 208 * vv + 128) >> 8;
                    b = (c + 516 * uu + 128) >> 8;
                }
            }
            uint32_t cr = clamp_u8(r);
            uint32_t cg = clamp_u8(g);
            uint32_t cb = clamp_u8(b);
            if (a < 255) {
                cr = (cr * a + 127) / 255;
                cg = (cg * a + 127) / 255;
                cb = (cb * a + 127) / 255;
            }
            dr[x] = ((uint32_t)a << 24) | (cr << 16) | (cg << 8) | cb;
        }
    }
    *out_w = w;
    *out_h = h;
    return 1;
}
"#;

const PANGOCAIRO_SHIM: &str = r#"
#include <cairo.h>
#include <pango/pangocairo.h>

PangoLayout *bg_pango_cairo_create_layout(cairo_t *cr) {
    return pango_cairo_create_layout(cr);
}

void bg_pango_cairo_update_layout(cairo_t *cr, PangoLayout *layout) {
    pango_cairo_update_layout(cr, layout);
}

void bg_pango_cairo_show_layout(cairo_t *cr, PangoLayout *layout) {
    pango_cairo_show_layout(cr, layout);
}
"#;

fn main() {
    for variable in [
        "PKG_CONFIG_PATH",
        "PKG_CONFIG_LIBDIR",
        "PKG_CONFIG_SYSROOT_DIR",
    ] {
        println!("cargo:rerun-if-env-changed={variable}");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));

    // 1. libvpx 单线程 VP9-alpha 解码 shim
    let vpx_shim = out.join("vpx-shim.c");
    std::fs::write(&vpx_shim, VPX_SHIM).expect("write vpx-shim.c");
    let mut vpx_build = cc::Build::new();
    vpx_build.file(&vpx_shim).opt_level(3);
    for inc in pkg_config_includes("vpx") {
        vpx_build.include(inc);
    }
    vpx_build.compile("bg_vpx_shim");
    emit_pkg_config_libs("vpx");

    // 2. pangocairo 气泡排版 shim
    let pc_shim = out.join("pangocairo-shim.c");
    std::fs::write(&pc_shim, PANGOCAIRO_SHIM).expect("write pangocairo-shim.c");
    let mut pc_build = cc::Build::new();
    pc_build.file(&pc_shim);
    for inc in pkg_config_includes("pangocairo") {
        pc_build.include(inc);
    }
    pc_build.compile("bg_pangocairo_shim");
    emit_pkg_config_libs("pangocairo");
}

fn pkg_config_includes(package: &str) -> Vec<PathBuf> {
    pkg_config("--cflags-only-I", package)
        .split_whitespace()
        .filter_map(|flag| flag.strip_prefix("-I"))
        .map(|p| PathBuf::from(p).components().collect())
        .collect()
}

fn emit_pkg_config_libs(package: &str) {
    for flag in pkg_config("--libs-only-L", package).split_whitespace() {
        if let Some(dir) = flag.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={dir}");
        }
    }
    for flag in pkg_config("--libs-only-l", package).split_whitespace() {
        if let Some(lib) = flag.strip_prefix("-l") {
            println!("cargo:rustc-link-lib=dylib={lib}");
        }
    }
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
