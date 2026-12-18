;;; %web-services 的文档注释也提到旧名。
(use-modules (gnu services shepherd))

(define %web-services
  (list (simple-service 'web demo-service-type
          (list (shepherd-service
                 (provision (list 'web))
                 (start #~(make-forkexec-constructor (list "web"))))))))
