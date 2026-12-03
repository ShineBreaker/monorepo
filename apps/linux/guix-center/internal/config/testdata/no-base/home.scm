;;; Home 层存在但没有任何集合。
(use-modules (gnu home))

(define %home
  (home-environment
   (packages (append))
   (services (append))))
