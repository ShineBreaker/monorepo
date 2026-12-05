;;; Web 服务。
(use-modules (gnu services shepherd))

(define %web-services
  (list (simple-service 'alpha demo-service-type
          (list (shepherd-service
                 (provision (list 'alpha))
                 (start #~(make-forkexec-constructor (list "alpha"))))))
        (simple-service 'beta demo-service-type
          (list (shepherd-service
                 (provision (list 'beta))
                 (start #~(make-forkexec-constructor (list "beta"))))))))

(define %same-file-services
  (list (simple-service 'gamma demo-service-type
          (list (shepherd-service
                 (provision (list 'gamma))
                 (start #~(make-forkexec-constructor (list "gamma"))))))))
