;;; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
;;; SPDX-License-Identifier: GPL-3.0-or-later
;;;
;;; nosd 各主题组件的开发期包定义：源码取本仓库检出的 apps/linux/nosd，
;;; 版本跟随各组件的 VERSION 文件（与 tools/release/build.py 的 read_version
;;; 一致）。固定版本的正式定义在 jeans channel，由它 pin 各组件
;;; <component>-v<version> tag 的提交。

(define-module (monorepo packages nosd themes)
  #:use-module (guix gexp)
  #:use-module ((guix licenses) #:prefix license:)
  #:use-module (guix packages)
  #:use-module (guix git-download)
  #:use-module (guix build-system copy)
  #:use-module (guix build-system trivial)
  #:use-module (gnu packages gtk)
  #:use-module (gnu packages qt)
  #:use-module (monorepo utils))

(define %source-dir (project-directory "apps/linux/nosd"))

(define (nosd-source)
  "本仓库检出的 nosd 目录；各主题包只安装自己的组件子树。"
  (local-file %source-dir "nosd-checkout"
              #:recursive? #t
              #:select? (git-predicate %source-dir)))

(define (component-version component)
  (first-line (in-vicinity %source-dir
                           (string-append "packages/" component "/VERSION"))))

(define %nosd-gtk-theme-version (component-version "nosd-gtk-theme"))
(define %nosd-kvantum-theme-version (component-version "nosd-kvantum-theme"))
(define %fcitx5-theme-nosd-version (component-version "fcitx5-theme-nosd"))

(define-public nosd-gtk-theme
  (package
    (name "nosd-gtk-theme")
    (version %nosd-gtk-theme-version)
    (source (nosd-source))
    (build-system copy-build-system)
    (arguments
     (list
      #:install-plan
      #~'(("packages/nosd-gtk-theme/nosd" "share/themes/nosd")
          ("packages/nosd-gtk-theme/nosd-dark" "share/themes/nosd-dark")
          ("packages/nosd-gtk-theme/README.md" "share/doc/nosd-gtk-theme/")
          ("packages/nosd-gtk-theme/README.zh_CN.md" "share/doc/nosd-gtk-theme/")
          ("packages/nosd-gtk-theme/CHANGELOG.md" "share/doc/nosd-gtk-theme/")
          ("packages/nosd-gtk-theme/LICENSE" "share/doc/nosd-gtk-theme/"))))
    ;; gtk-engines supplies the GTK 2 murrine engine the themes draw with.
    (inputs (list gtk-engines))
    (home-page "https://github.com/nosDshell/nosd")
    (synopsis "DDE 15-style GTK themes for the nosDshell desktop")
    (description
     "The nosd and nosd-dark GTK 2/3/4 themes (including Cinnamon,
GNOME Shell, Metacity, Unity and Xfwm4 skins).  Every colour literal is
routed through @@define-color so nosDshell can inject a wallpaper-derived
palette without editing any theme file.  Shape tokens follow
@file{spec/tokens.toml} in the nosd monorepo.")
    (license license:gpl3+)))

(define-public nosd-kvantum-theme
  (package
    (name "nosd-kvantum-theme")
    (version %nosd-kvantum-theme-version)
    (source (nosd-source))
    (build-system copy-build-system)
    (arguments
     (list
      #:install-plan
      #~'(("packages/nosd-kvantum-theme/nosd" "share/Kvantum/nosd")
          ("packages/nosd-kvantum-theme/CHANGELOG.md" "share/doc/nosd-kvantum-theme/"))))
    ;; kvantum provides the Qt-side style plugin consuming the theme.
    (inputs (list kvantum))
    (home-page "https://github.com/nosDshell/nosd")
    (synopsis "nosd Kvantum theme for Qt applications")
    (description
     "The nosd and nosdDark Kvantum widget themes shipped for nosDshell,
with the light theme and its dark variant in the same directory (the layout
Kvantum uses to pick a variant by QStyle key).  Installs as
@file{share/Kvantum/nosd}; nosDshell renders its own
wallpaper-derived colours into the user copy at runtime.")
    (license license:gpl3+)))

(define-public fcitx5-theme-nosd
  (package
    (name "fcitx5-theme-nosd")
    (version %fcitx5-theme-nosd-version)
    (source (nosd-source))
    (build-system copy-build-system)
    (arguments
     (list
      #:install-plan
      #~'(("packages/fcitx5-theme-nosd/nosd" "share/fcitx5/themes/nosd")
          ("packages/fcitx5-theme-nosd/nosd-dark" "share/fcitx5/themes/nosd-dark")
          ("packages/fcitx5-theme-nosd/README.md" "share/doc/fcitx5-theme-nosd/")
          ("packages/fcitx5-theme-nosd/CHANGELOG.md" "share/doc/fcitx5-theme-nosd/"))))
    (home-page "https://github.com/nosDshell/nosd")
    (synopsis "deepin-style fcitx5 input method skins")
    (description
     "The nosd and nosd-dark fcitx5 skins for the nosDshell desktop,
installed under @file{share/fcitx5/themes/}.")
    (license license:gpl3+)))

;;; Union of all theme components — the one-stop install matching the old
;;; nosd-app-themes package's coverage (plus the fcitx5 skins).
(define-public nosd-themes
  (package
    (name "nosd-themes")
    (version (package-version nosd-gtk-theme))
    (source #f)
    (build-system trivial-build-system)
    (arguments
     (list
      #:modules '((guix build union))
      #:builder
      #~(begin
          (use-modules (guix build union))
          (union-build #$output
                       (list #$nosd-gtk-theme
                             #$nosd-kvantum-theme
                             #$fcitx5-theme-nosd)))))
    (inputs (list nosd-gtk-theme nosd-kvantum-theme fcitx5-theme-nosd))
    (home-page "https://github.com/nosDshell/nosd")
    (synopsis "All nosd themes (GTK + Kvantum + fcitx5)")
    (description
     "Union package installing every nosd theme component at once:
nosd-gtk-theme, nosd-kvantum-theme and fcitx5-theme-nosd.")
    (license license:gpl3+)))
