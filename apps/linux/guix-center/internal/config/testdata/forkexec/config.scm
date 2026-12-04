;;; forkexec argv 的测试仓库：file-append 程序、字符串参数与 local-file 引用。
(use-modules (gnu services shepherd))

(define %demo-services
  (list (simple-service 'demo-service shepherd-root-service-type
          (list (shepherd-service
                 (provision (list 'demo))
                 (documentation "Demo daemon.")
                 (start #~(make-forkexec-constructor
                           (list #$@(list (file-append demo-pkg "/bin/demo")
                                          "--verbose"
                                          (local-file "demo.scm")
                                          "mode=fast"))
                           #:log-file "/var/log/demo.log"))
                 (stop #~(make-kill-destructor)))))))
