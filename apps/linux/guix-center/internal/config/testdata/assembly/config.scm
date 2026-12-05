;;; 装配判定夹具：服务与包是符号引用的 append 清单，固件是包变量值；
;;; %system-mixed-services 是混合 define，让环境装配没有全覆盖。
(load "modules/system/mixed.scm")
(load "modules/system/services.scm")
(load "modules/system/packages.scm")
(load "modules/system/firmware.scm")
(use-modules (gnu))

(define %system
  (operating-system
   (host-name "fixture")
   (services (append %system-all-services %system-extra-services))
   (packages (append %system-packages %system-other-packages))
   (firmware %system-firmware)))

%system
