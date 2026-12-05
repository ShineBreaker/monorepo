;;; 移动服务测试入口：服务集合由模块 define 提供，环境引用它。
(load "modules/services/guix/web.scm")
(load "modules/services/guix/network.scm")
(load "modules/services/guix/empty.scm")
(use-modules (gnu))

(define %system
  (operating-system
   (host-name "fixture")
   (services (append %web-services %base-services))))

%system
