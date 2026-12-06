;;; 桌面软件包（频道 guix，分类 desktop）。
;;; 包不需要 use-modules，字符串规格由频道解析。
(define %desktop-packages
  (specifications->packages
   '(;; —— 字体 ——
     "font-awesome"

     ;; —— 工具 ——
     "ripgrep"
     "fd"
     "emacs")))
