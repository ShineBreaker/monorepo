;;; 控制台服务：每台虚拟终端一个 kmscon，字号与引擎共用。
(define %system-console-services
  (map (lambda (tty)
         (service kmscon-service-type
                  (kmscon-configuration
                   (virtual-terminal tty)
                   (font-engine "pango")
                   (font-size 24))))
       '("tty2" "tty3" "tty4" "tty5" "tty6")))

;;; 成帧器的引擎字段是计算形式：模板仍识别，字段只读。
(define %system-greeters
  (map (lambda (tty)
         (service kmscon-service-type
                  (kmscon-configuration
                   (virtual-terminal tty)
                   (font-engine (string-append "pango" "-greeter")))))
       (list "tty2")))
