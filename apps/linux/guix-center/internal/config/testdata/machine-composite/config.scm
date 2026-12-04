;;; 复合值内的机器引用：字段值不是整体 machine-ref，但内部嵌着档案键。
(load "machines.scm")
(load "lib/kernel.scm")
(use-modules (gnu))

(define %system
  (operating-system
   (host-name (machine-required 'host-name))
   (timezone (string-append "Etc/" (machine-required 'tz)))
   (kernel-arguments %system-kernel-arguments)))

%system
