;;; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
;;;
;;; SPDX-License-Identifier: MIT

;;; 开发环境：direnv 的 `use guix` 读取本文件（`guix shell manifest.scm --search-paths`）。
;;; MyGo 1.0 原生 UI 在运行期 dlopen GTK 4 与 pango/cairo 文本栈，gtk（GTK 4）
;;; 与 pango、harfbuzz 必须在环境里；Bun 只有 Web 前端才需要，本项目不用。
;;; 有了 guix.scm 之后，`use guix` 会改为加载包自身的输入，本文件退居备用。
(specifications->manifest
 (list "go"
       "git"
       "gtk"
       "pango"
       "cairo"
       "harfbuzz"))
