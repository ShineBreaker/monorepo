;;; 独立的 Home 入口。
(use-modules (gnu home)
             (gnu home services))

(load "modules/packages/guix/home.scm")
(load "modules/services/guix/home-base.scm")
(load "modules/services/guix/home-ssh.scm")
(load "modules/services/guix/games.scm")

(define %home
  (home-environment
   (packages (append %home-base-packages
                     %home-apps-packages))
   (services (append %home-base-services
                     %home-ssh-services
                     %games-services))))

%home
