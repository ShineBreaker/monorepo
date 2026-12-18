;;; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
;;;
;;; SPDX-License-Identifier: MIT

;;; monorepo 各包模块共用的定位工具。

(define-module (monorepo utils)
  #:export (project-directory))

;; 仓库根 = 本文件所在目录向上三层（modules/monorepo/utils.scm）。
;; 这里不能用 current-source-directory：经 guix 的 -L 加载模块时它展开为 #f，
;; 所以改为在加载时按 %load-path 找到本文件；load-path 可能是相对项，故规范成绝对路径。
(define %repository-root
  (canonicalize-path
   (dirname (dirname (dirname (search-path %load-path "monorepo/utils.scm"))))))

(define (project-directory name)
  "返回仓库根下项目目录 NAME（如 \"apps/linux/guix-center\"）的绝对路径。"
  (string-append %repository-root "/" name))
