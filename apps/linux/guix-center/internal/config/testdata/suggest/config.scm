;;; 用来测落点建议的仓库。
(use-modules (gnu))

(load "modules/packages/guix/system.scm")
(load "modules/packages/guix/games.scm")
(load "modules/services/guix/system.scm")
(load "modules/services/guix/ssh.scm")

(define %system
  (operating-system
   (host-name "suggest")
   (packages (append %system-packages))
   (services (append %system-services))))
