;;; 基础服务。
(use-modules (gnu services))

(define %base-services
  (list (service syslog-service-type)
        (service openssh-service-type
                 (openssh-configuration
                  (password-authentication? #t)))))
