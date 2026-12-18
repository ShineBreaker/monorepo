(use-modules (gnu services shepherd))

(define %system-base-services
  (list (simple-service 'base demo-service-type
          (list (shepherd-service
                 (provision (list 'base))
                 (start #~(make-forkexec-constructor (list "base"))))))))

(define %system-other-services
  (list (simple-service 'other demo-service-type
          (list (shepherd-service
                 (provision (list 'other))
                 (start #~(make-forkexec-constructor (list "other"))))))))

(define %system-services
  (append %system-base-services %system-other-services))

(define %system-extra-services
  (append %system-base-services %system-other-services))

(define %system-all-services
  (append %system-services %system-mixed-services))
