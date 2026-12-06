(define %scripts
  (list #~(begin
            (mkdir-p "/etc/x")
            (chmod "/etc/x" #o755)) ; trailing note
        #~(begin
            (display "hi"))))

;; standalone comment
(define %long-list
  (list alpha
        beta
        gamma
        delta
        epsilon
        zeta
        eta
        theta))
(define p
  '(quoted list here))
(define q
  `(quasi ,unquote
          ,@splicing))
