(define %system-packages
  (append %system-base-packages %system-other-packages))

(define %system-base-packages
  (list hello))

(define %system-other-packages
  (list guile))
