;;; 包集合的唯一形状：specifications 锚点。
(define %system-packages
  (specifications->packages
   '(;; 基础
     "bash"
     "coreutils"
     ;; 工具
     "ripgrep")))
