;;; 符号引用：环境集合的条目写在模块文件的 define 里，入口只列名字。
;;; 与真机迁移后的布局同形，迁移前的单文件形态由 real-shape 复刻。
(use-modules (gnu)
             (gnu services))

(load "modules/system/base-packages.scm")
(load "modules/system/base-services.scm")
(load "modules/system/dup-a.scm")
(load "modules/system/dup-b.scm")
(load "modules/system/more-services.scm")
(load "modules/system/file-systems.scm")
(load "modules/system/kernel.scm")
(load "modules/home/base-packages.scm")
(load "modules/home/base-services.scm")

;;; 同名的本地定义优先于模块里的同名定义。
(define %pick-services
  (list (service pick-local-service-type)))

(define %system
  (operating-system
   (host-name "symbols")
   (kernel %system-kernel)
   (kernel-arguments %system-kernel-arguments)
   (bootloader %system-bootloader)
   (packages (append %system-base-packages
                     (list "c")))
   (services (append
              %system-console-services
              %system-base-daemons
              %base-services
              %dup-services
              (list (service nginx-service-type))
              (simple-service 'extra etc-service-type (list "x"))
              (map (lambda (tty) (service kmscon-service-type)) '("tty2" "tty3"))))
   (file-systems %file-systems-config)))

(define %home
  (home-environment
   (packages (append %home-base-packages))
   (services (append %home-base-services))))

%system
%home
