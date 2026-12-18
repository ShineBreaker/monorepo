;;; Home SSH 服务。
(use-modules (gnu home services ssh))

(define %home-ssh-services
  (list (service home-openssh-service-type
                 (home-openssh-configuration
                  (host "localhost")))))
