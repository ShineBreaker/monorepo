;;; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
;;;
;;; SPDX-License-Identifier: LicenseRef-MITNC-1.0

;;; bot-glance 的开发期包定义（monorepo channel 的模块，源码取当前检出）：
;;; Cargo Workspace 的桌面二进制、桌面入口与 DSH 插件。
;;;
;;; 在仓库根执行（justfile 的 pkg-build / pkg-install 已封装）：
;;;   guix build -L modules bot-glance         构建当前检出
;;;   guix package -L modules -i bot-glance    安装到当前 profile
;;;
;;; 固定版本的正式包定义在 jeans channel。

(define-module (monorepo packages bot-glance)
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

(define %source-dir (project-directory "apps/agents/bot-glance"))

(define %cargo-inputs
  (cargo-inputs-from-lockfile (in-vicinity %source-dir "Cargo.lock")))

;; 版本的事实源是 Workspace 根 Cargo.toml 的 [workspace.package].version，
;; scripts/release.mjs 升版本时改它。
(define %version
  (call-with-input-file (in-vicinity %source-dir "Cargo.toml")
    (lambda (port)
      (let loop ((in-workspace? #f))
        (let ((line (read-line port)))
          (cond
           ((eof-object? line)
            (error "Cargo.toml 的 [workspace.package] 缺少 version"))
           ((string-match "^\\[workspace\\.package\\]" line) (loop #t))
           ((string-match "^\\[" line) (loop #f))
           (in-workspace?
            (let ((m (string-match "^[ \t]*version *= *\"([^\"]+)\"" line)))
              (if m (match:substring m 1) (loop in-workspace?))))
           (else (loop in-workspace?))))))))

(define-public bot-glance
(package
 (name "bot-glance")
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
   ;; Workspace 根是虚拟清单，安装目标必须显式指向桌面二进制所在的成员包。
   #:cargo-install-paths ''("crates/bot-glance")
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
                  (desktop (string-append out "/share/applications/bot-glance.desktop")))
             (mkdir-p (dirname desktop))
             (copy-file "assets/bot-glance.desktop" desktop)
             (substitute* desktop
               (("@out@") out)))))
       (add-after 'install-desktop-file 'install-icons
         (lambda* (#:key outputs #:allow-other-keys)
           (let* ((out (assoc-ref outputs "out"))
                  (svg (string-append out "/share/icons/hicolor/scalable/apps/bot-glance.svg"))
                  (png (string-append out "/share/icons/hicolor/512x512/apps/bot-glance.png")))
             (mkdir-p (dirname svg))
             (mkdir-p (dirname png))
             (copy-file "assets/bot-glance.svg" svg)
             (copy-file "assets/bot-glance.png" png))))
       ;; DSH 设置插件是纯 JS，不需要在构建期跑 Node；只安装运行时文件，测试留在仓库里。
       (add-after 'install 'install-bot-glance-dsh-plugin
         (lambda* (#:key outputs #:allow-other-keys)
           (let* ((out (assoc-ref outputs "out"))
                  (plugin (string-append out "/share/bot-glance/plugin")))
             (mkdir-p (string-append plugin "/lib"))
            (for-each (lambda (file)
                        (copy-file (string-append "plugins/bot-glance-dsh-plugin/" file)
                                   (string-append plugin "/" file)))
                      '("cordis.patch.yml" "package.json"))
            (copy-recursively "plugins/bot-glance-dsh-plugin/lib"
                              (string-append plugin "/lib")))))
       ;; DS Bot 适配是包内附带的第二个 DSH 插件：只装运行时文件，测试留在仓库里。
       (add-after 'install-bot-glance-dsh-plugin 'install-bot-glance-dsbot-plugin
         (lambda* (#:key outputs #:allow-other-keys)
           (let* ((out (assoc-ref outputs "out"))
                  (plugin (string-append out "/share/bot-glance/dsbot-plugin")))
             (mkdir-p (string-append plugin "/lib"))
            (for-each (lambda (file)
                        (copy-file (string-append "plugins/bot-glance-dsbot-plugin/" file)
                                   (string-append plugin "/" file)))
                      '("cordis.patch.yml" "package.json"))
            (copy-recursively "plugins/bot-glance-dsbot-plugin/lib"
                              (string-append plugin "/lib")))))
       ;; Alma 桌宠桥接插件：纯 JS/TS 文件，不需要构建期 Node。
       (add-after 'install-bot-glance-dsbot-plugin 'install-bot-glance-alma-plugin
         (lambda* (#:key outputs #:allow-other-keys)
           (let* ((out (assoc-ref outputs "out"))
                  (plugin (string-append out "/share/bot-glance/alma-plugin")))
             (mkdir-p plugin)
             (for-each (lambda (file)
                         (copy-file (string-append "plugins/bot-glance-alma-plugin/" file)
                                    (string-append plugin "/" file)))
                       '("manifest.json" "main.ts" "LICENSE")))))
       (add-after 'install 'glib-or-gtk-compile-schemas
         (assoc-ref glib-or-gtk:%standard-phases 'glib-or-gtk-compile-schemas))
       (add-after 'install 'glib-or-gtk-wrap
         (assoc-ref glib-or-gtk:%standard-phases 'glib-or-gtk-wrap))
       ;; cargo-build-system 不会自动跑 glib-or-gtk-wrap；它收集 XDG_DATA_DIRS / GTK_PATH /
       ;; GIO_EXTRA_MODULES，但不设 locale 与 gdk-pixbuf loader 路径，这里补齐。
       ;; GUIX_LOCPATH 必须覆盖成真实目录：guix shell/profile 的首项是符号链接，
       ;; Guix 的 webkitgtk 补丁用 --ro-bind-try 把它挂进 bwrap 会让 WebKit 沙箱起不来。
       (add-after 'glib-or-gtk-wrap 'wrap-bot-glance
         (lambda* (#:key inputs outputs #:allow-other-keys)
           (let ((bin (string-append (assoc-ref outputs "out") "/bin/bot-glance")))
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
                webkitgtk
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
 (synopsis "Native GTK4 companion and on-demand WebKit shell for DeepSeek Harness")
 (description "bot-glance provides a lightweight native GTK4 floating widget and an on-demand WebKitGTK main window for a local DeepSeek Harness web service.")
 (home-page #f)
 (license mitnc-1.0)))
