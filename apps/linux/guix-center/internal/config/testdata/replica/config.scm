;;; 循环生成：服务与文件系统都由 (map …) 生成，define 的值只有一个表达式。
;;; 实例清单是字面列表：(quote …) 与 (list …) 各一处。
(use-modules (gnu)
             (gnu services))

(load "modules/system/base-services.scm")
(load "modules/system/file-systems.scm")
(load "modules/system/plain-map.scm")

(define %system
  (operating-system
   (host-name "replica")
   (services (append %system-console-services
                     %base-services))
   (file-systems (append %bind-mounts
                         %base-file-systems))))

%system
