;;; 装配层引用与局部遮蔽。
(define %other-services
  (list (simple-service 'other demo-service-type
          (list (shepherd-service
                 (provision (list 'other))
                 (start #~(make-forkexec-constructor (list "other"))))))))

(define %system-services
  (append %web-services %other-services))

(define %shadowed
  (let ((%web-services %other-services))
    %web-services))
