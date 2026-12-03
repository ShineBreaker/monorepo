;;; Buildable split config for the load-versus-bundle derivation check.
(use-modules (gnu)
             (gnu system)
             (gnu system file-systems))

(load "modules/boot.scm")
(load "modules/files.scm")
(load "modules/packages.scm")
(load "modules/services.scm")

(define %system
  (operating-system
   (host-name "bundle-test")
   (timezone "UTC")
   (locale "en_US.utf8")
   (bootloader %bootloader)
   (file-systems %file-systems)
   (users (cons (user-account
                 (name "test")
                 (group "users")
                 (supplementary-groups '("wheel")))
                %base-user-accounts))
   (packages (append %base-packages %extra-packages))
   (services (append %base-services %extra-services))))

%system
