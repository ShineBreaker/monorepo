;;; 排序夹具入口。
(use-modules (gnu))

(load "modules/system/svc.scm")

(define %system
  (operating-system
   (host-name "example")))
