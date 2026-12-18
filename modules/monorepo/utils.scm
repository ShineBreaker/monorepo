;;; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
;;;
;;; SPDX-License-Identifier: MIT

;;; monorepo 各包模块共用的定位工具。

(define-module (monorepo utils)
  #:use-module (ice-9 rdelim)
  #:use-module (ice-9 regex)
  #:use-module (ice-9 textual-ports)
  #:export (project-directory file-string first-line first-match))

;; 仓库根 = 本文件所在目录向上三层（modules/monorepo/utils.scm）。
;; 这里不能用 current-source-directory：经 guix 的 -L 加载模块时它展开为 #f，
;; 所以改为在加载时按 %load-path 找到本文件；load-path 可能是相对项，故规范成绝对路径。
(define %repository-root
  (canonicalize-path
   (dirname (dirname (dirname (search-path %load-path "monorepo/utils.scm"))))))

(define (project-directory name)
  "返回仓库根下项目目录 NAME（如 \"apps/linux/guix-center\"）的绝对路径。"
  (string-append %repository-root "/" name))

;; 版本事实源各项目不同：有的写在 VERSION 这种单行文件里，有的嵌在
;; Cargo.toml、Version.qml 等文件的某个字段里。

(define (file-string path)
  "返回文件 PATH 的全部内容。"
  (call-with-input-file path (lambda (port) (get-string-all port))))

(define (first-line path)
  "返回文件 PATH 的第一行。"
  (call-with-input-file path read-line))

(define (first-match pattern text)
  "返回 PATTERN 在 TEXT 里第一个匹配的捕获组；没有匹配时返回 #f。"
  (let ((m (string-match pattern text)))
    (and m (match:substring m 1))))
