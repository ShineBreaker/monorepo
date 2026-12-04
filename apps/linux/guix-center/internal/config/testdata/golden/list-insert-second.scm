;;; append 形状的字段与集合：真机配置里的 kernel-arguments / packages / services。
(use-modules (gnu)
             (gnu services))

(define %swap-uuid "1234-abcd")

(define %system
  (operating-system
   (host-name "append")
   (kernel-arguments
    (append (list (string-append "resume=" %swap-uuid))
            (list "quiet" "loglevel=0" "nowatchdog")
            %default-kernel-arguments))
   (packages (append (list emacs)
                     %base-packages))
   (services (append (list (service syslog-service-type)
                           (service openssh-service-type
                                    (openssh-configuration
                                     (password-authentication? #t))))
                     %base-services))))
%system
