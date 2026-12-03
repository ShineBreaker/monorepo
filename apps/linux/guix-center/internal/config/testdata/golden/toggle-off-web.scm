;;; 入口：按依赖顺序 load 模块，再定义 %system。
;;; 关掉一个模块只改下面 (append …) 里的一行：注释掉即停用。
(use-modules (gnu)
             (gnu services)
             (guix gexp))

(load "modules/system/base.scm")
(load "modules/system/kernel.scm")
(load "modules/packages/guix/base.scm")
(load "modules/packages/guix/desktop.scm")
(load "modules/packages/guix/symbols.scm")
(load "modules/services/guix/base.scm")
(load "modules/services/guix/ssh.scm")
(load "modules/services/guix/web.scm")

(define %system
  (operating-system
   (host-name "example")
   (timezone "Asia/Shanghai")
   (locale "zh_CN.utf8")
   (kernel linux)
   (kernel-arguments (list "quiet" "splash"))
   (firmware (list linux-firmware))
   (bootloader (bootloader-configuration
                (bootloader grub-efi-bootloader)))
   (users (cons* (user-account
                  (name "alice")
                  (group "users")
                  (supplementary-groups '("wheel" "netdev")))
                 %base-user-accounts))

   ;; 系统软件包（基础集合）
   (packages (append %base-packages
                     ;; %desktop-packages
                     ))

   ;; 系统服务（基础集合）：每行一个模块，注释掉即停用
   (services (append %base-services
                     %ssh-services
                     ;; %web-services
                     ;; %nss-services
                     #|%extra-services|#
                     ))))

%system
