;;; 混合 define：服务形态与 udev 规则形态并排。模型不把整条 define
;;; 推断成服务集合，因为 udev-rules-service 不是 (service …) 形态。
(define %system-mixed-services
  (list (simple-service 'mixed demo-service-type
          (list (shepherd-service
                 (provision (list 'mixed))
                 (start #~(make-forkexec-constructor (list "mixed"))))))
        (udev-rules-service 'mixed-rule
                            (udev-rule "99-mixed.rules" "KERNEL==\"mixed\", MODE=\"0660\""))))
