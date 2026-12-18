;;; 迁移前单文件形态的节选：services 的 (append …) 多块混排。
;;; 形状取自 Guix-configs 的 tmp/config.scm：map 块、let 块、字面 list
;;; 块、直接写成参数的 simple-service、外部符号 %base-…-services。
(use-modules (gnu)
             (gnu home)
             (gnu home services)
             (gnu services))

(define %system
  (operating-system
   (host-name "real-shape")
   (services
    (append
     (map (lambda (tty)
            (service kmscon-service-type
                     (kmscon-configuration (virtual-terminal tty))))
          '("tty2" "tty3"))
     (let ([bees-uuid "0000"]
           [script (program-file "run" #~(exit 0))])
       (list (shepherd-service (provision '(beesd))
                               (start #~(lambda _ #t)))))
     (list (simple-service 'beesd-conf etc-service-type
                           (list "bees.conf")))
     (simple-service 'root-services shepherd-root-service-type
                     (list (shepherd-service (provision '(fstrim))
                                             (start #~(lambda _ #t)))))
     %base-services))))

(define %home
  (home-environment
   (services
    (append
     (list (service home-telemetry-service-type))
     (list (simple-service 'extend-fontconfig home-fontconfig-service-type
                           (list "/run/current-system/profile/share/fonts")))
     (simple-service 'adhoc-services home-shepherd-service-type
                     (list (shepherd-service (provision '(adhoc-services))
                                             (start #~(lambda _ #t)))))
     %base-home-services))))

%system
%home
