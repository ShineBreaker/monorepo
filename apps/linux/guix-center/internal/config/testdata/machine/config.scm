;;; 机器档案测试仓库的入口。
(load "machines.scm")
(use-modules (gnu))

(define %system
  (operating-system
   (host-name "fixture")))
%system
