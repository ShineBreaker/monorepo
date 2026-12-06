;;; 内核参数。
(define %sysctl
  '(;; —— 网络 ——
    ("net.ipv4.ip_forward" . "0")

    ;; —— 内存 ——
    ("vm.swappiness" . "10")
    ("fs.inotify.max_user_watches" . "524288")))

;;; 启动参数。
(define %boot-arguments
  (list "quiet" "splash"))
