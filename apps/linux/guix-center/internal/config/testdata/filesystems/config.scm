;;; 文件系统集合的测试仓库：字面记录、subvol 与 bind 的 map 展开。
(load "machines.scm")
(define username "brokenshine")
(load "lib/fs.scm")
(use-modules (gnu))

(define %system
  (operating-system
   (host-name "fixture")))

%system
