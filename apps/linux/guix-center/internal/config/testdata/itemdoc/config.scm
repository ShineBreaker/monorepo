;;; 条目注释夹具入口。
(use-modules (gnu))

(load "modules/system/facts.scm")

(define %system
  (operating-system
   (host-name "example")))
