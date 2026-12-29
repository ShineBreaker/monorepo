;;; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
;;;
;;; SPDX-License-Identifier: LicenseRef-MITNC-1.0

;;; bot-glance 的开发期包定义（monorepo channel 的模块，源码取当前检出）：
;;; 双进程 Cargo Workspace（零 GTK 常驻守护进程 `bot-glance` + 按需 GTK4 前端 `bot-glance-ui`）。
;;; 守护进程的 ELF 依赖不等于整个输出的 Guix 闭包；后者还包括 GTK4 的
;;; 传递媒体依赖、动态加载模块、外部命令和两套插件。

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
  #:use-module (gnu packages compression)
  #:use-module (gnu packages freedesktop)
  #:use-module (gnu packages glib)
  #:use-module (gnu packages gnome)
  #:use-module (gnu packages gtk)
  #:use-module (gnu packages image)
  #:use-module (gnu packages pkg-config)
  #:use-module (gnu packages pulseaudio)
  #:use-module (gnu packages rust)
  #:use-module (gnu packages video)
  #:use-module (gnu packages xdisorg))

(define %source-dir (project-directory "apps/agents/bot-glance"))
(define %dsh-i18n-dir (project-directory "packages/rust/dsh-i18n"))

(define %dsh-i18n-source
  (local-file %dsh-i18n-dir
              "dsh-i18n-src"
              #:recursive? #t
              #:select? (tracked-file-predicate %dsh-i18n-dir)))

(define %cargo-inputs
  (cargo-inputs-from-lockfile (in-vicinity %source-dir "Cargo.lock")))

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
      ;; 同时安装零 GTK 守护进程与按需 GTK4 前端两个二进制。
      #:cargo-install-paths ''("crates/bot-glance" "crates/bot-glance-ui")
      #:imported-modules (append %cargo-build-system-modules
                                 (source-module-closure
                                  '((guix build glib-or-gtk-build-system))))
      #:modules '((guix build cargo-build-system)
                  ((guix build glib-or-gtk-build-system) #:prefix glib-or-gtk:)
                  (guix build utils))
      #:phases
      #~(modify-phases %standard-phases
          ;; 补齐 monorepo 共享 Rust crate（与 tooling/scripts/archive-release-source.py 同口径）。
          (add-before 'configure 'vendor-shared-crates
            (lambda _
              (mkdir-p "vendor/dsh-i18n")
              (copy-recursively #$%dsh-i18n-source "vendor/dsh-i18n")
              (substitute* "crates/bot-glance-core/Cargo.toml"
                (("../../../../../packages/rust/dsh-i18n")
                 "../../vendor/dsh-i18n"))))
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
          (add-after 'install 'install-bot-glance-alma-plugin
            (lambda* (#:key outputs #:allow-other-keys)
              (let* ((out (assoc-ref outputs "out"))
                     (plugin (string-append out "/share/bot-glance/alma-plugin")))
                (mkdir-p plugin)
                (for-each (lambda (file)
                            (copy-file (string-append "plugins/bot-glance-alma-plugin/" file)
                                       (string-append plugin "/" file)))
                          '("manifest.json" "main.ts" "LICENSE"))
                (copy-file "plugins/shared/bot-glance-driver-client.mjs"
                           (string-append plugin "/driver-client.mjs")))))
          (add-after 'install-bot-glance-alma-plugin 'install-bot-glance-dsh-plugin
            (lambda* (#:key outputs #:allow-other-keys)
              (let* ((out (assoc-ref outputs "out"))
                     (plugin (string-append out "/share/bot-glance/dsh-plugin")))
                (mkdir-p (string-append plugin "/lib"))
                (for-each (lambda (file)
                            (copy-file (string-append "plugins/bot-glance-dsh-plugin/" file)
                                       (string-append plugin "/" file)))
                          '("package.json" "cordis.patch.yml" "LICENSE"))
                (for-each (lambda (file)
                            (copy-file (string-append "plugins/bot-glance-dsh-plugin/lib/" file)
                                       (string-append plugin "/lib/" file)))
                          '("index.js" "client.js"))
                (copy-file "plugins/shared/bot-glance-driver-client.mjs"
                           (string-append plugin "/lib/driver-client.mjs")))))
          (add-after 'install 'glib-or-gtk-compile-schemas
            (assoc-ref glib-or-gtk:%standard-phases 'glib-or-gtk-compile-schemas))
          (add-after 'install 'glib-or-gtk-wrap
            (assoc-ref glib-or-gtk:%standard-phases 'glib-or-gtk-wrap))
          (add-after 'glib-or-gtk-wrap 'wrap-bot-glance-binaries
            (lambda* (#:key outputs #:allow-other-keys)
              (let* ((out (assoc-ref outputs "out"))
                     (daemon (string-append out "/bin/bot-glance"))
                     (ui (string-append out "/bin/bot-glance-ui")))
                (wrap-program daemon
                  `("PATH" ":" prefix (,(string-append #$pulseaudio "/bin")))
                  `("GUIX_LOCPATH" ":" = (,(string-append #$glibc-utf8-locales "/lib/locale")))
                  `("BOT_GLANCE_UI_BIN" = (,ui)))
                (wrap-program ui
                  `("PATH" ":" prefix (,(string-append #$wl-clipboard "/bin")))
                  `("GUIX_LOCPATH" ":" = (,(string-append #$glibc-utf8-locales "/lib/locale")))
                  `("GDK_DISABLE" = ("gl,vulkan"))
                  `("GSK_RENDERER" = ("cairo"))
                  `("MALLOC_ARENA_MAX" = ("2"))
                  `("GUIX_GDK_PIXBUF_MODULE_FILES" ":" prefix
                    (,(string-append #$gdk-pixbuf "/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache")
                     ,(string-append #$librsvg "/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache"))))))))))
    (inputs
     (append %cargo-inputs
             (list libvpx
                   cairo
                   pango
                   glib
                   glib-networking
                   pulseaudio
                   wl-clipboard
                   gtk
                   gtk4-layer-shell
                   wayland
                   librsvg
                   gdk-pixbuf
                   libtiff
                   xz
                   bash-minimal
                   glibc-utf8-locales)))
    (native-inputs (list pkg-config wayland-protocols))
    (synopsis "Ultra-lightweight dual-process Wayland desktop companion for Alma and DSH")
    (description "bot-glance splits its desktop companion into a zero-GTK, zero-GStreamer resident Wayland daemon (native wl_shm + Cairo + single-threaded libvpx VP9-alpha pet/badge + tray) and an on-demand GTK4 UI process for settings, quick prompt, big bang and toasts.")
    (home-page #f)
    (license mitnc-1.0)))
