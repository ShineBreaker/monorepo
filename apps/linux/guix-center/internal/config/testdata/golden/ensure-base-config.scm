;;; 缺少四个基础集合的仓库。
(use-modules (gnu))

(load "modules/packages/guix/system.scm")
(load "modules/services/guix/system.scm")

(define %system
  (operating-system
   (host-name "bare")
   (timezone "UTC")
   (locale "en_US.utf8")
   (packages (append %system-packages))
   (services (append %system-services))))
