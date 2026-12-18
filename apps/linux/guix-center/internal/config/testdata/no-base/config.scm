;;; 缺少四个基础集合的仓库。
(use-modules (gnu))

(define %system
  (operating-system
   (host-name "bare")
   (timezone "UTC")
   (locale "en_US.utf8")
   (packages (append))
   (services (append))))
