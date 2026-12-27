;;; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
;;;
;;; SPDX-License-Identifier: LicenseRef-MITNC-1.0

;;; dsh-glance 的开发期包定义（monorepo channel 的模块，源码取当前检出）：
;;; 独立 GTK4 + WebKit6 的 DSH Web 前端外壳、桌面入口与外观插件。
;;;
;;; 在仓库根执行（justfile 的 pkg-build / pkg-install 已封装）：
;;;   guix build -L modules dsh-glance         构建当前检出
;;;   guix package -L modules -i dsh-glance    安装到当前 profile
;;;
;;; 固定版本的正式包定义在 jeans channel。

(define-module (monorepo packages dsh-glance)
  #:use-module (ice-9 rdelim)
  #:use-module (ice-9 regex)
  #:use-module (guix packages)
  #:use-module (guix gexp)
  #:use-module (monorepo utils)
  #:use-module (guix modules)
  #:use-module (guix build-system cargo)
  #:use-module (guix import crate)
  #:use-module (gnu packages bash)
  #:use-module (gnu packages base)
  #:use-module (gnu packages freedesktop)
  #:use-module (gnu packages gtk)
  #:use-module (gnu packages gstreamer)
  #:use-module (gnu packages compression)
  #:use-module (gnu packages gnome)
  #:use-module (gnu packages pkg-config)
  #:use-module (gnu packages regex)
  #:use-module (gnu packages rust)
  #:use-module (gnu packages webkit))

(define %source-dir (project-directory "apps/agents/dsh-glance"))

(define %cargo-inputs
  (cargo-inputs-from-lockfile (in-vicinity %source-dir "Cargo.lock")))

;; 版本的事实源是 Cargo.toml 的 [package].version，
;; scripts/release.mjs 升版本时改它。
(define %version
  (call-with-input-file (in-vicinity %source-dir "Cargo.toml")
    (lambda (port)
      (let loop ((in-workspace? #f))
        (let ((line (read-line port)))
          (cond
           ((eof-object? line)
            (error "Cargo.toml 的 [package] 缺少 version"))
           ((string-match "^\\[package\\]" line) (loop #t))
           ((string-match "^\\[" line) (loop #f))
           (in-workspace?
            (let ((m (string-match "^[ \t]*version *= *\"([^\"]+)\"" line)))
              (if m (match:substring m 1) (loop in-workspace?))))
           (else (loop in-workspace?))))))))

(define-public dsh-glance
(package
 (name "dsh-glance")
 (version %version)
 (source (local-file %source-dir
                     #:recursive? #t
                     #:select? (tracked-file-predicate %source-dir)))
 (build-system cargo-build-system)
 (arguments
  (list
   #:install-source? #f
   #:tests? #f
   #:rust rust
   #:cargo-build-flags ''("--release")
   ;; cargo-build-system 默认只导入自己的构建模块；自定义 #:modules 用到的
   ;; glib-or-gtk-build-system 必须显式列进 imported-modules，否则构建器找不到它。
   #:imported-modules (append %cargo-build-system-modules
                              (source-module-closure
                               '((guix build glib-or-gtk-build-system))))
   #:modules '((guix build cargo-build-system)
               ((guix build glib-or-gtk-build-system) #:prefix glib-or-gtk:)
               (guix build utils))
   #:phases
   #~(modify-phases %standard-phases
       ;; guix 的 cargo-build-system 总是设置 RUSTONIG_SYSTEM_LIBONIG=1，onig_sys 会经
       ;; pkg-config 查找系统 oniguruma；必须让 oniguruma.pc 出现在 PKG_CONFIG_PATH 中，
       ;; 否则构建在 build.rs 阶段失败。
       (add-before 'configure 'set-oniguruma-pkg-config-path
         (lambda* (#:key inputs #:allow-other-keys)
           (let ((pkgconfig (string-append (assoc-ref inputs "oniguruma")
                                            "/lib/pkgconfig"))
                 (zstd-pkgconfig (string-append (assoc-ref inputs "zstd")
                                                "/lib/pkgconfig")))
             (setenv "PKG_CONFIG_PATH"
                     (string-append zstd-pkgconfig ":" pkgconfig ":"
                                     (or (getenv "PKG_CONFIG_PATH") ""))))))
       (add-after 'install 'install-desktop-file
         (lambda* (#:key outputs #:allow-other-keys)
           (let* ((out (assoc-ref outputs "out"))
                  (desktop (string-append out "/share/applications/dsh-glance.desktop")))
             (mkdir-p (dirname desktop))
             (copy-file "assets/dsh-glance.desktop" desktop)
             (substitute* desktop
               (("@out@") out)))))
       (add-after 'install-desktop-file 'install-icons
         (lambda* (#:key outputs #:allow-other-keys)
           (let* ((out (assoc-ref outputs "out"))
                  (svg (string-append out "/share/icons/hicolor/scalable/apps/dsh-glance.svg"))
                  (png (string-append out "/share/icons/hicolor/512x512/apps/dsh-glance.png")))
             (mkdir-p (dirname svg))
             (mkdir-p (dirname png))
             (copy-file "assets/dsh-glance.svg" svg)
             (copy-file "assets/dsh-glance.png" png))))
       ;; 外观插件与 DS-Bot 适配插件：纯 JS，只在构建期安装运行时文件，测试留在仓库。
       (add-after 'install 'install-dsh-glance-plugin
         (lambda* (#:key outputs #:allow-other-keys)
           (let* ((out (assoc-ref outputs "out"))
                  (plugin (string-append out "/share/dsh-glance/plugin")))
             (mkdir-p (string-append plugin "/lib"))
             (for-each (lambda (file)
                         (copy-file (string-append "plugins/dsh-glance-plugin/" file)
                                    (string-append plugin "/" file)))
                       '("cordis.patch.yml" "package.json" "LICENSE"))
             (copy-recursively "plugins/dsh-glance-plugin/lib"
                               (string-append plugin "/lib")))))
       (add-after 'install-dsh-glance-plugin 'install-dsh-glance-dsbot-plugin
         (lambda* (#:key outputs #:allow-other-keys)
           (let* ((out (assoc-ref outputs "out"))
                  (plugin (string-append out "/share/dsh-glance/dsbot-plugin")))
             (mkdir-p (string-append plugin "/lib"))
             (for-each (lambda (file)
                         (copy-file (string-append "plugins/dsh-glance-dsbot-plugin/" file)
                                    (string-append plugin "/" file)))
                       '("cordis.patch.yml" "package.json" "LICENSE"))
             (copy-recursively "plugins/dsh-glance-dsbot-plugin/lib"
                               (string-append plugin "/lib")))))
       (add-after 'install 'glib-or-gtk-compile-schemas
         (assoc-ref glib-or-gtk:%standard-phases 'glib-or-gtk-compile-schemas))
       (add-after 'install 'glib-or-gtk-wrap
         (assoc-ref glib-or-gtk:%standard-phases 'glib-or-gtk-wrap))
       ;; cargo-build-system 不会自动跑 glib-or-gtk-wrap；它收集 XDG_DATA_DIRS / GTK_PATH /
       ;; GIO_EXTRA_MODULES，但不设 locale 与 gdk-pixbuf loader 路径，这里补齐。
       ;; GUIX_LOCPATH 必须覆盖成真实目录：guix shell/profile 的首项是符号链接，
       ;; Guix 的 webkitgtk 补丁用 --ro-bind-try 把它挂进 bwrap 会让 WebKit 沙箱起不来。
       (add-after 'glib-or-gtk-wrap 'wrap-dsh-glance
         (lambda* (#:key inputs outputs #:allow-other-keys)
           (let ((bin (string-append (assoc-ref outputs "out") "/bin/dsh-glance")))
             (wrap-program bin
               `("GUIX_LOCPATH" ":" = (,(string-append #$glibc-utf8-locales "/lib/locale")))
               `("GUIX_GDK_PIXBUF_MODULE_FILES" ":" prefix
                 (,(string-append #$gdk-pixbuf "/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache")
                  ,(string-append #$librsvg "/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache")))
               ;; 桌宠的 VP9-alpha 解码：matroskademux/vp9dec/appsink/videoconvert + codecalpha。
               `("GST_PLUGIN_SYSTEM_PATH" ":" prefix
                 (,(string-append #$gstreamer "/lib/gstreamer-1.0")
                  ,(string-append #$gst-plugins-base "/lib/gstreamer-1.0")
                  ,(string-append #$gst-plugins-good "/lib/gstreamer-1.0")
                  ,(string-append #$gst-plugins-bad "/lib/gstreamer-1.0"))))))))))
 (inputs
  (append %cargo-inputs
  (list oniguruma
        (list zstd "lib")
        gtk
                gtk4-layer-shell
                wayland
                librsvg
                glib-networking
                gdk-pixbuf
                gstreamer
                gst-plugins-base
                gst-plugins-good
                gst-plugins-bad
                bash-minimal
                glibc-utf8-locales)))
 (native-inputs (list pkg-config wayland-protocols))
 (synopsis "Native GTK4 WebKit shell for DeepSeek Harness web frontend")
 (description "dsh-glance is a standalone native GTK4 + WebKit6 shell for a local DeepSeek Harness web frontend, with dsh:// deep link handling and DSH appearance plugins.")
 (home-page #f)
 (license mitnc-1.0)))
