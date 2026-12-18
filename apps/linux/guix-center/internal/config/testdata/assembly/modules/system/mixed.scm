;;; 混合 define：服务形态与一个计算形式并排。模型不把整条 define
;;; 推断成服务集合，因为 program-file 不是服务形态。
(define %system-mixed-services
  (list (simple-service 'mixed demo-service-type
          (list (shepherd-service
                 (provision (list 'mixed))
                 (start #~(make-forkexec-constructor (list "mixed"))))))
        (program-file "mixed-helper" #~(display "mixed"))))
