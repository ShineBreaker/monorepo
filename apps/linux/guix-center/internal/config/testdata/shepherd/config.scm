(use-modules (gnu)
             (gnu home)
             (gnu services)
             (gnu services shepherd))

;;; Home shepherd services whose configuration is the shepherd-service
;;; record itself: the three shapes the home layer uses.
(define %home-shepherd-services
  (list (simple-service 'dbus home-shepherd-service-type
                        (list (shepherd-service
                               (provision '(dbus))
                               (start #~(const #t))
                               (stop #~(const #f)))))
        (simple-service 'adhoc-services home-shepherd-service-type
                        (list (shepherd-service
                               (provision '(adhoc-services))
                               (requirement '(dbus))
                               ;; 一次性触发：扫描 ad-hoc 服务目录
                               (one-shot? #t)
                               (auto-start? #t)
                               (respawn? #f)
                               (documentation
                                "扫描 ad-hoc 服务目录并交给 shepherd 管理（一次性触发）")
                               (start #~(lambda args
                                          ((make-forkexec-constructor
                                            (list #$(local-file "adhoc-services")
                                                  "reload")
                                            #:log-file "/tmp/adhoc-services.log")
                                           args)))
                               (stop #~(make-kill-destructor)))))
        (simple-service 'cpu-dma-latency-service home-shepherd-service-type
                        (list (shepherd-service
                               (provision '(cpu-dma-latency))
                               (start #~(begin
                                          (use-modules (ice-9 binary-ports))
                                          (let ([port (open-file "/dev/cpu_dma_latency" "wb")])
                                            (put-bytevector port #vu8(0 0 0 0))))))
                              (shepherd-service
                               (provision '(ac-cpu-dma-policy))
                               (requirement '(cpu-dma-latency))
                               (auto-start? #f)
                               (respawn? #f)
                               (documentation
                                "Hold /dev/cpu_dma_latency=0 to keep C-states shallow.")
                               (start #~(begin
                                          (sleep 86400))))))
        (simple-service 'dbus home-shepherd-service-type
                        (list (shepherd-service
                               (provision '(dbus-extra))
                               (start #~(const #t)))))
        (simple-service 'empty-home-shepherd home-shepherd-service-type)))
