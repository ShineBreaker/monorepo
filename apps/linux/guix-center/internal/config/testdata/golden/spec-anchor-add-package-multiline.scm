(use-modules (gnu))
(define %extra-packages
  (append
   (specifications->packages
    '(;; 基础
      "a"
      "b:doc"
      "c"))
   (list my-fix)))
