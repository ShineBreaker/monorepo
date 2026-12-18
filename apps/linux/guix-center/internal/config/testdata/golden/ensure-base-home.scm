;;; Home 层存在但没有任何集合。
(use-modules (gnu home))

(load "modules/packages/guix/home.scm")
(load "modules/services/guix/home.scm")

(define %home
  (home-environment
   (packages (append %home-packages))
   (services (append %home-services))))
