;;; 重命名夹具：环境装配层引用 web 集合。
(load "modules/system/web.scm")
(load "modules/system/assembly.scm")
(load "modules/system/quoted.scm")
(use-modules (gnu))

(define %system
  (operating-system
   (host-name "fixture")
   (services (append %web-services %other-services))))

%system
