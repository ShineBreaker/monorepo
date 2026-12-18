(use-modules (gnu home services)
             (gnu services))

;;; 列表形配置的服务。
(define %env-services
  (list (simple-service 'environment-variables
                        home-environment-variables-service-type
                        (append
                         '(("ANDROID_HOME" . "$HOME/Programs/Android/SDK")
                           ("BROWSER" . "zen")
                           ("EDITOR" . "neomacsclient"))
                         `(("QT_PLUGIN_PATH" . ,(string-append "$HOME/a:" "$HOME/b"))
                           ("HISTFILE" . "$XDG_STATE_HOME/bash_history"))))
        (service home-bash-service-type
                 (append '("export A=1" "export B=2")))
        (service gexp-service-type
                 #~(begin (use-modules (gnu)) #t))))
