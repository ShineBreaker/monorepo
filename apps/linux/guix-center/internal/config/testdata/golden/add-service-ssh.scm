;;; SSH 服务（频道 guix，分类 ssh）。文件头部就是它需要的导入。
(use-modules (gnu services ssh))

(define %ssh-services
  (list (service openssh-service-type
                 (openssh-configuration
                  (password-authentication? #f)
                  (permit-root-login 'prohibit-password)))
        (service openssh-service-type (openssh-configuration))))
