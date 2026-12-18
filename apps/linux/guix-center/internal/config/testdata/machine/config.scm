;;; 机器档案测试仓库的入口：机器相关字段经 machine-ref/machine-required
;;; 读档案，其余字段是普通值。
(load "machines.scm")
(use-modules (gnu) (gnu services) (gnu services ssh))

(define %system
  (operating-system
   (host-name (machine-required 'host-name))
   (timezone (machine-ref 'timezone "Asia/Shanghai"))
   (locale (machine-required 'locale))
   (kernel-arguments (machine-required 'kernel-hardware-arguments))
   (kernel (machine-ref 'kernel))))

(define %services
  (list (service guix-service-type
                 (guix-configuration
                  (http-proxy (machine-ref 'guix-http-proxy))))
        (service openssh-service-type
                 (openssh-configuration
                  (password-authentication? (machine-required 'ssh-password?))))))

%system
