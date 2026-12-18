;; term-mania 开发环境 manifest（Guix）
;;
;; 用法：
;;   GUIX_STATE_DIRECTORY=$HOME/.cache/guix-state \
;;   GUIX_DAEMON_SOCKET=/var/guix/daemon-socket/socket \
;;     guix shell -m manifest.scm
;;   （justfile 的 `gx` 变量已封装上述前缀；直接 `just env` / `just build` 等）
;;
;; 为什么需要这两个环境变量（本机 Guix System 特性）：
;;   - `/var/guix` 与 `$HOME` 是只读挂载（btrfs ro），guix shell 无法在其中
;;     创建临时 profile → 用 GUIX_STATE_DIRECTORY 重定向到可写的 ~/.cache
;;   - GUIX_STATE_DIRECTORY 同时改变 daemon socket 查找路径 → 用
;;     GUIX_DAEMON_SOCKET 指回真实 socket /var/guix/daemon-socket/socket
;;
;; 依赖说明（对应 Cargo.toml 各依赖的系统需求）：
;;   - rust + rust:cargo + rust:tools  rustc、cargo、clippy 与 rustfmt 分属不同输出
;;   - `gcc-toolchain` gcc/ld/binutils：Rust 链接器。Guix 的 rust 包隐含依赖
;;                     不会自动进入 `guix shell`，必须显式提供；且该包不提供
;;                     `cc` 符号，cargo 构建需 RUSTFLAGS="-C linker=gcc"
;;                     （justfile 已封装）
;;   - `alsa-lib`      cpal 的 ALSA 后端（Linux）编译与运行均需要 libasound
;;   - `pkg-config`    alsa-sys 构建脚本通过 pkg-config 查找 libasound
;;
;; 运行时可选（音频输出到 PulseAudio/PipeWire 时）：
;;   guix shell -m manifest.scm alsa-plugins-pulseaudio -- term-mania play x.osu
;;   （cpal 0.15 走 ALSA；ALSA 的 pulse 插件负责桥接。直接输出到 ALSA 设备则不需要）
;;
;; 其余依赖（symphonia/rubato/ratatui/crossterm/ringbuf/evdev/libc）均为纯 Rust，
;; 无需系统库。
(specifications->manifest
  '("rust"            ; rustc
    "rust:cargo"      ; cargo 是 rust 包的独立输出
    "rust:tools"      ; clippy 与 rustfmt 是 rust 包的独立输出
    "gcc-toolchain"   ; gcc + ld（链接必需）
    "alsa-lib"        ; libasound：cpal Linux 后端
    "pkg-config"))    ; alsa-sys 构建脚本查找 libasound
