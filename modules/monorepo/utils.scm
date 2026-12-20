;;; SPDX-FileCopyrightText: 2026 BrokenShine <xchai404@gmail.com>
;;;
;;; SPDX-License-Identifier: LicenseRef-MITNC-1.0

;;; monorepo 各包模块共用的定位工具。

(define-module (monorepo utils)
  #:use-module (ice-9 popen)
  #:use-module (ice-9 rdelim)
  #:use-module (ice-9 regex)
  #:use-module (ice-9 string-fun)
  #:use-module (ice-9 textual-ports)
  #:use-module (ice-9 vlist)
  #:use-module (guix licenses)
  #:use-module (srfi srfi-1)
  #:export (project-directory file-string first-line first-match
            tracked-file-predicate mitnc-1.0))

(define mitnc-1.0
  (license "MITNC-1.0"
           "https://github.com/the-shop/mitnc/blob/main/LICENSE"
           "MIT + NO CLAUDE License (LicenseRef-MITNC-1.0), source-available and not OSI open source"))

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

;; 各包的 source 是整目录 local-file，取源时用下面的谓词只收已跟踪的文件。
;; 不用 (guix git-download) 的 git-predicate：它经 libgit2，读不了 SHA-256 仓库，
;; 出错时又只返回 #f，guix 会把 #f 当谓词调用，报错看不出原因。

(define (tracked-file-predicate directory)
  "返回供 local-file 的 #:select? 使用的谓词：DIRECTORY 的 git 检出里被跟踪的文件，
以及其下有被跟踪文件的目录为真。"
  (define (parents path)
    ;; "a/b/c" 的各级父目录：("a" "a/b")
    (let loop ((rest (string-split path #\/)) (prefix "") (acc '()))
      (if (null? (cdr rest))
          (reverse acc)
          (let ((prefix (if (string-null? prefix) (car rest) (string-append prefix "/" (car rest)))))
            (loop (cdr rest) prefix (cons prefix acc))))))
  (define (index entries)
    (fold (lambda (entry result) (vhash-cons entry #t result)) vlist-null entries))
  (define tracked
    (delay
     (let* ((port (open-pipe* OPEN_READ "git" "-C" directory "ls-files" "-z"))
            (output (get-string-all port))
            (status (close-pipe port)))
       (unless (eqv? (logand status #xFF) EXIT_SUCCESS)
         (error "git ls-files 失败" directory status))
       (let ((paths (string-split (string-trim-right output #\nul) #\nul)))
         (values (index paths) (index (append-map parents paths)))))))
  (lambda (file stat)
    (call-with-values (lambda () (force tracked))
      (lambda (files dirs)
        (and (string-prefix? (string-append directory "/") file)
             (let ((relative (substring file (+ (string-length directory) 1))))
               (and (vhash-assoc relative (if (eq? (stat:type stat) 'directory) dirs files))
                    #t)))))))
