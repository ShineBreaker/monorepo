;;; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
;;;
;;; SPDX-License-Identifier: LicenseRef-MITNC-1.0

;;; 开发环境：direnv 的 `use guix` 读取本文件（`guix shell manifest.scm --search-paths`）。
;;; MyGo 1.0 原生 UI 在运行期 dlopen GTK 4 与 pango/cairo 文本栈，gtk（GTK 4）
;;; 与 pango、harfbuzz 必须在环境里；Bun 只有 Web 前端才需要，本项目不用。
;;; 按包自身的输入进环境要显式指定：guix shell -D -L <仓库根>/modules guix-center。
(specifications->manifest
 (list "go"
       "git"
       "gtk"
       "pango"
       "cairo"
       "harfbuzz"))
