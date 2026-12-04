;;; 内核参数：append 的切片混有机器档案键。
(define %system-kernel-arguments
  (append (list (string-append "resume=" (machine-required 'swap-uuid)))
          (machine-required 'kernel-hardware-arguments)
          (list "quiet" "loglevel=0")
          %default-kernel-arguments))
