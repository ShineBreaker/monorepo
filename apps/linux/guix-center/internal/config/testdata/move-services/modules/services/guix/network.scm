;;; 网络服务：目标 define 已存在，且已在环境的引用链里。
(use-modules (gnu services shepherd))

(define %network-services
  (list (simple-service 'existing demo-service-type
          (list (shepherd-service
                 (provision (list 'existing))
                 (start #~(make-forkexec-constructor (list "existing"))))))))
