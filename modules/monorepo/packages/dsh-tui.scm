;;; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
;;;
;;; SPDX-License-Identifier: LicenseRef-MITNC-1.0

;;; dsh-tui 的开发期包定义（monorepo channel 的模块，源码取当前检出）：
;;; 纯终端 DSH Workspace + DS-Bot 客户端，零图形/Wayland/GStreamer 依赖。
;;;
;;; 在仓库根执行（justfile 的 pkg-build / pkg-install 已封装）：
;;;   guix build -L modules dsh-tui         构建当前检出
;;;   guix package -L modules -i dsh-tui    安装到当前 profile
;;;
;;; 固定版本的正式包定义在 jeans channel。

(define-module (monorepo packages dsh-tui)
  #:use-module (ice-9 rdelim)
  #:use-module (ice-9 regex)
  #:use-module (guix packages)
  #:use-module (guix gexp)
  #:use-module (guix build-system cargo)
  #:use-module (guix import crate)
  #:use-module (monorepo utils))

(define %source-dir (project-directory "apps/agents/dsh-tui"))

(define %cargo-inputs
  (cargo-inputs-from-lockfile (in-vicinity %source-dir "Cargo.lock")))

;; 版本的事实源是 Cargo.toml 的 [package].version，scripts/release.mjs 升版本时改它。
(define %version
  (call-with-input-file (in-vicinity %source-dir "Cargo.toml")
    (lambda (port)
      (let loop ((in-package? #f))
        (let ((line (read-line port)))
          (cond
           ((eof-object? line)
            (error "Cargo.toml 的 [package] 缺少 version"))
           ((string-match "^\\[package\\]" line) (loop #t))
           ((string-match "^\\[" line) (loop #f))
           (in-package?
            (let ((m (string-match "^[ \t]*version *= *\"([^\"]+)\"" line)))
              (if m (match:substring m 1) (loop in-package?))))
           (else (loop in-package?))))))))

(define-public dsh-tui
  (package
    (name "dsh-tui")
    (version %version)
    (source
     (local-file %source-dir
                 #:recursive? #t
                 #:select? (tracked-file-predicate %source-dir)))
    (build-system cargo-build-system)
    (arguments
     (list
      #:install-source? #f
      #:tests? #f
      #:cargo-build-flags ''("--release" "--locked")))
    (inputs %cargo-inputs)
    (synopsis "Terminal client for DeepSeek Harness Workspace and DS-Bot")
    (description
     "dsh-tui is a self-contained terminal client for a local DeepSeek Harness
web workspace and the DS-Bot local API.  It renders an opencode-style terminal
interface and has no GTK, WebKit, GStreamer, or Wayland dependencies.")
    (home-page #f)
    (license mitnc-1.0)))
