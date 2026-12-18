#!/bin/sh
exec guile --no-auto-compile -e main -s "$0" "$@"
!#

;; 仓库自己的部署入口，不需要 blue 或 Guix Center。直接运行 ./apply.scm --help。
(use-modules (ice-9 match) (ice-9 regex) (srfi srfi-1))

(define system-flags '())
(define home-flags '())
(define build-flags '())

(define (fail message . args)
  (apply format (current-error-port) (string-append "apply.scm: " message "~%") args)
  (exit 1))

(define (usage port)
  (display "用法：./apply.scm [--print] 命令
  build [system|home]    构建，不激活（默认 system）
  dry-run [system|home]  让 Guix 预估构建，不激活
  reconfigure           应用系统配置，仅此操作可能请求提权
  home                  以当前用户应用 home.scm
  --print               只列出参数，不启动命令
新仓库先核对硬件、用户和当前频道；没有锁时可运行：
  guix describe -f channels > channel.lock
不要覆盖已有锁。独立 Home 的入口是同目录下的 home.scm。
" port))

(define (regular? path)
  (and (file-exists? path) (eq? 'regular (stat:type (stat path)))))

;; 只读 describe -f channels 的数据形状。空锁、仅锁分支或截断的重定向产物
;; 都不是可复现输入，不能回退到当前 guix 或可变的 channels.scm。
(define (pinned-channel? entry)
  (match entry
    (('channel fields ...)
     (match (filter (match-lambda (('commit . _) #t) (_ #f)) fields)
       (((_ (? string? rev))) (string-match "^[0-9a-fA-F]{40}([0-9a-fA-F]{24})?$" rev))
       (_ #f)))
    (_ #f)))

(define (require-lock)
  (let ((path (or (find regular? '("channel.lock" "source/channel.lock")) "channel.lock")))
    (unless (regular? path)
      (fail "缺少 ~a。请先核实当前频道，用 guix describe -f channels 生成锁。" path))
    (unless (catch 'read-error
              (lambda ()
                (call-with-input-file path
                  (lambda (port)
                    (match (read port)
                      (('list first rest ...)
                       (and (every pinned-channel? (cons first rest)) (eof-object? (read port))))
                      (_ #f)))))
              (lambda _ #f))
      (fail "~a 不是固定每个频道提交的锁；请核对 guix describe -f channels 的输出。" path))
    path))

;; 明确列为参数，不经 shell 拼接。预演在 system* 前返回，包括 sudo。
(define (run print? lock root? . args)
  (let ((argv (append (if (and root? (not (zero? (geteuid)))) '("sudo" "--") '())
                      (list "guix" "time-machine" "-C" lock "--") args)))
    (format #t "~s~%" argv)
    (force-output)
    (unless print?
      (let ((status (apply system* argv)))
        (unless (zero? status)
          (exit (or (status:exit-val status) (+ 128 (status:term-sig status)))))))))

(define (entry subsystem)
  (let ((path (if (string=? subsystem "home") "home.scm" "config.scm")))
    (unless (regular? path) (fail "找不到 ~a。请先准备该层的配置。" path))
    path))

(define (dispatch print? args)
  (match args
    (((or "build" "dry-run") . target)
     (let ((subsystem (match target
                        (() "system")
                        (((or "system" "home")) (car target))
                        (_ (fail "构建目标只接受 system 或 home。")))))
       (apply run print? (require-lock) #f subsystem "build" (entry subsystem)
              (append (if (string=? (car args) "dry-run") '("--dry-run") '()) build-flags))))
    (("reconfigure")
     (apply run print? (require-lock) #t "system" "reconfigure" (entry "system") system-flags))
    (("home")
     (apply run print? (require-lock) #f "home" "reconfigure" (entry "home") home-flags))
    (_ (usage (current-error-port)) (exit 2))))

(define (main argv)
  (chdir (dirname (canonicalize-path (car argv))))
  (match (cdr argv)
    (("--help") (usage (current-output-port)))
    (("--print" . args) (dispatch #t args))
    (args (dispatch #f args))))
